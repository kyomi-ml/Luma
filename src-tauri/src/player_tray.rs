//! Tray commands are snapshots. A stale Like click carries the old occurrence
//! ticket and cannot toggle the current recording after a track/profile change.
pub(crate) mod palette;
use crate::{Ui, reveal, send};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{
    AppHandle, Manager, Wry,
    menu::{Menu, MenuBuilder, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

const PLAYER: &str = "player";
#[derive(Default)]
pub struct Session {
    epoch: AtomicU64,
    revision: AtomicU64,
}

fn cut(text: &str, limit: usize) -> String {
    let mut length = 0;
    text.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take_while(|c| {
            length += c.len_utf16();
            length <= limit
        })
        .collect()
}

#[derive(Debug)]
pub(crate) struct Status<'a> {
    pub(crate) en: bool,
    pub(crate) text: String,
    pub(crate) tooltip: String,
    pub(crate) toggle: &'static str,
    pub(crate) like: &'static str,
    pub(crate) ticket: Option<&'a str>,
    pub(crate) queue: bool,
    pub(crate) next: bool,
}

pub(crate) fn status(v: &Value) -> Status<'_> {
    let en = v["en"] == true;
    let label = |ru, english| if en { english } else { ru };
    let hidden = v["hidden"] != false;
    let phase = v["state"].as_str().unwrap_or("idle");
    let queue = v["hasQueue"] == true;
    let text = match phase {
        "playing" => label("Сейчас играет", "Playing"),
        "paused" => label("Пауза", "Paused"),
        "loading" => label("Загрузка", "Loading"),
        _ => label("Нет воспроизведения", "Not playing"),
    };
    let title = if hidden {
        label("Приватный режим", "Private mode").to_string()
    } else {
        cut(v["title"].as_str().unwrap_or(""), 90)
    };
    let text = if title.is_empty() || !queue {
        text.to_owned()
    } else {
        format!("{text} · {title}")
    };
    let ticket = v["ticket"].as_str().filter(|t| {
        !hidden
            && queue
            && phase != "loading"
            && t.len() == 36
            && t.bytes().all(|n| n.is_ascii_hexdigit() || n == b'-')
    });
    Status {
        en,
        tooltip: cut(&format!("Luma · {text}"), 126),
        text: text.replace('&', "&&"),
        ticket,
        queue,
        next: queue && v["hasNext"] == true,
        toggle: match phase {
            "playing" => label("Пауза", "Pause"),
            "loading" => label("Остановить загрузку", "Stop loading"),
            _ => label("Играть", "Play"),
        },
        like: if ticket.is_some() && v["favorite"] == true {
            label("Убрать лайк", "Unlike")
        } else {
            label("Нравится", "Like")
        },
    }
}

fn menu(app: &AppHandle, view: &Status) -> tauri::Result<Menu<Wry>> {
    let label = |ru, english| if view.en { english } else { ru };
    let item =
        |id: &str, text: &str, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let mut builder = MenuBuilder::new(app)
        .item(&item("status", &view.text, false)?)
        .text("open", label("Открыть Luma", "Open Luma"))
        .separator()
        .item(&item(
            "prev",
            label("Предыдущий трек", "Previous track"),
            view.queue,
        )?)
        .item(&item("toggle", view.toggle, view.queue)?)
        .item(&item(
            "next",
            label("Следующий трек", "Next track"),
            view.next,
        )?);
    if let Some(ticket) = view.ticket {
        builder = builder.item(&item(&format!("like:{ticket}"), view.like, true)?);
    }
    builder
        .separator()
        .text("quit", label("Выйти", "Quit"))
        .build()
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let menu = menu(app, &status(&Value::Null))?;
    let icon = TrayIconBuilder::with_id(PLAYER)
        .tooltip("Luma")
        .icon(tauri::image::Image::from_bytes(include_bytes!(
            "../../public/tray.png"
        ))?)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => reveal(app),
            "quit" => {
                if app.state::<Ui>().ready.load(Ordering::Acquire) {
                    send(app, "request-close", Value::Null)
                } else {
                    app.exit(0);
                }
            }
            key @ ("prev" | "toggle" | "next") => send(app, "control", json!(key)),
            key => {
                if let Some(ticket) = key.strip_prefix("like:") {
                    send(app, "tray-like", json!(ticket))
                }
            }
        })
        .on_tray_icon_event(|icon, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                reveal(icon.app_handle())
            }
        })
        .build(app)?;
    let _ = icon.with_inner_tray_icon(|tray| {
        // SAFETY: Tauri runs this closure on the icon owner's thread.
        unsafe { palette::attach(tray.window_handle(), "graphite") };
    });
    Ok(())
}

pub fn reset(app: &AppHandle, epoch: u64) {
    let ui = app.state::<Ui>();
    ui.tray_session.epoch.store(epoch, Ordering::Release);
    ui.tray_session.revision.store(0, Ordering::Release);
    apply(app, json!({"epoch":epoch,"revision":0,"hidden":true}));
}

pub fn apply(app: &AppHandle, snapshot: Value) {
    let Some(epoch) = snapshot["epoch"].as_u64() else {
        return;
    };
    let Some(revision) = snapshot["revision"].as_u64() else {
        return;
    };
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        let ui = h.state::<Ui>();
        let session = &ui.tray_session;
        if !ui.tray_ready.load(Ordering::Acquire)
            || epoch != session.epoch.load(Ordering::Acquire)
            || revision < session.revision.load(Ordering::Acquire)
        {
            return;
        }
        let unavailable = || {
            // An inaccessible icon must never be the only way back to the app.
            ui.tray_ready.store(false, Ordering::Release);
            ui.tray.store(false, Ordering::Release);
            if let Some(w) = h.get_webview_window("main")
                && matches!(w.is_visible(), Ok(false))
            {
                reveal(&h);
            }
        };
        let Some(icon) = h.tray_by_id(PLAYER) else {
            unavailable();
            return;
        };
        session.revision.store(revision, Ordering::Release);
        let palette = match snapshot["silver"].as_str() {
            Some("black") => "black",
            Some("silver") => "silver",
            _ => "graphite",
        };
        let _ = icon.with_inner_tray_icon(move |tray| {
            // SAFETY: the live tray handle belongs to this UI thread.
            unsafe { palette::attach(tray.window_handle(), palette) };
        });
        let view = status(&snapshot);
        if icon.set_tooltip(Some(&view.tooltip)).is_err()
            || menu(&h, &view)
                .and_then(|next| icon.set_menu(Some(next)))
                .is_err()
        {
            let _ = icon.set_visible(false);
            unavailable();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_shell_tray_hides_private_metadata_and_validates_tickets() {
        let ticket = "ff776800-5377-4b79-9f4f-2fff0000d900";
        let mut data = json!({"ticket":ticket,"title":"Q & R\tTest","hidden":false,
          "state":"playing","hasQueue":true,"hasNext":true,"favorite":true});
        let view = status(&data);
        assert!(view.next && view.queue);
        assert_eq!(view.toggle, "Пауза");
        assert_eq!(view.ticket, Some(ticket));
        assert_eq!(view.like, "Убрать лайк");
        assert!(view.text.contains("Q && RTest"));
        data["en"] = json!(true);
        data["hidden"] = json!(true);
        let view = status(&data);
        assert_eq!(view.text, "Playing · Private mode");
        assert!(!view.tooltip.contains("Test"));
        assert_eq!(view.ticket, None);
        data["hidden"] = json!(false);
        data["state"] = json!("loading");
        data["title"] = json!("🟡".repeat(90));
        assert_eq!(status(&data).ticket, None);
        assert!(status(&data).tooltip.encode_utf16().count() <= 126);
        data["state"] = json!("paused");
        data["ticket"] = json!("open");
        assert_eq!(status(&data).toggle, "Play");
        assert_eq!(status(&data).ticket, None);
    }
}
