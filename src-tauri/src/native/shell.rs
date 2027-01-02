use crate::{Reply, player_tray::status};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use luma_runtime::Notify;
use serde_json::{Value, json};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

fn menu(v: &Value) -> Menu {
    let s = status(v);
    let label = |ru, en| if s.en { en } else { ru };
    let menu = Menu::new();
    let item = |id: &str, name: &str, enabled: bool| {
        let _ = menu.append(&MenuItem::with_id(id, name, enabled, None));
    };
    item("status", &s.text, false);
    item("open", label("Открыть Luma", "Open Luma"), true);
    let _ = menu.append(&PredefinedMenuItem::separator());
    item("prev", label("Предыдущий трек", "Previous track"), s.queue);
    item("toggle", s.toggle, s.queue);
    item("next", label("Следующий трек", "Next track"), s.next);
    if let Some(ticket) = s.ticket {
        item(&format!("like:{ticket}"), s.like, true);
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    item("exit", label("Выйти", "Quit"), true);
    menu
}
fn tray(notify: Notify) -> Option<TrayIcon> {
    let image = image::load_from_memory(include_bytes!("../../../public/tray.png"))
        .ok()?
        .into_rgba8();
    let (w, h) = image.dimensions();
    let icon = Icon::from_rgba(image.into_raw(), w, h).ok()?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Luma")
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .with_menu(Box::new(menu(&Value::Null)))
        .build()
        .ok()?;
    let send = notify.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            send("reveal", Value::Null);
        }
    }));
    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| match ev.id.as_ref() {
        "open" => notify("reveal", Value::Null),
        "exit" => notify("exit", Value::Null),
        action @ ("prev" | "toggle" | "next") => notify("control", json!(action)),
        key => {
            if let Some(token) = key.strip_prefix("like:") {
                notify("tray-like", json!(token))
            }
        }
    }));
    Some(tray)
}
fn parse(bindings: &Value) -> Result<Vec<(&'static str, HotKey)>, String> {
    let mut keys = vec![];
    for action in [
        "prev",
        "toggle",
        "next",
        "mute",
        "like",
        "sound",
        "back10",
        "forward10",
    ] {
        if let Some(key) = bindings[action].as_str().filter(|s| !s.is_empty()) {
            if !key.contains('+') || key.len() > 60 {
                return Err("Добавьте клавишу-модификатор".into());
            }
            let accelerator = key.parse().map_err(|_| "Проверьте сочетание клавиш")?;
            if keys.iter().any(|(_, k)| *k == accelerator) {
                return Err("Сочетания должны различаться".into());
            }
            keys.push((action, accelerator));
        }
    }
    Ok(keys)
}

pub struct Shell {
    tray: Option<TrayIcon>,
    palette: String,
    last: Value,
    manager: Option<GlobalHotKeyManager>,
    keys: Vec<(&'static str, HotKey)>,
}
fn tray_view(v: &Value) -> Value {
    // SMTC can display a lyric in place of the artist. The tray always uses
    // the sanitized artist and never includes that line or a private title.
    let mut title = String::new();
    if v["private"] == false {
        title.push_str(v["title"].as_str().unwrap_or_default());
        if !title.is_empty()
            && let Some(artist) = v["artist"].as_str().filter(|s| !s.is_empty())
        {
            title.push_str(" — ");
            title.push_str(artist);
        }
    }
    json!({"hidden":v["private"],"en":v["en"],"state":v["status"],"title":title,
        "hasQueue":v["canPlay"]==true||v["canPause"]==true,"hasNext":v["canNext"],
        "favorite":v["favorite"],"ticket":v["ticket"]})
}
impl Shell {
    pub fn new(notify: Notify) -> Self {
        if cfg!(any(test, feature = "qa")) {
            return Self {
                tray: None,
                palette: String::new(),
                last: Value::Null,
                manager: None,
                keys: vec![],
            };
        }
        let tray = tray(notify.clone());
        let manager = GlobalHotKeyManager::new().ok();
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            if ev.state == HotKeyState::Pressed {
                notify("key", json!(ev.id));
            }
        }));
        Self {
            tray,
            palette: String::new(),
            last: Value::Null,
            manager,
            keys: vec![],
        }
    }
    pub fn hotkey(&self, id: u32) -> Option<&'static str> {
        self.keys.iter().find(|(_, k)| k.id() == id).map(|p| p.0)
    }
    pub fn ready(&self) -> bool {
        self.tray.is_some()
    }
    pub fn set_palette(&mut self, name: &str) {
        if self.palette != name
            && let Some(icon) = &self.tray
        {
            // SAFETY: Shell owns the tray icon on the native event-loop thread.
            unsafe { crate::player_tray::palette::attach(icon.window_handle(), name) };
            name.clone_into(&mut self.palette);
        }
    }
    pub fn bind(&mut self, bindings: &Value) -> Reply {
        let keys = parse(bindings)?;
        if keys == self.keys || cfg!(feature = "qa") {
            return Ok(json!(true));
        }
        let g = self
            .manager
            .as_ref()
            .ok_or("Недоступны глобальные сочетания клавиш")?;
        let mut added = Vec::new();
        for (_, key) in &keys {
            if self.keys.iter().any(|(_, k)| k == key) {
                continue;
            }
            if g.register(*key).is_err() {
                let _ = g.unregister_all(&added);
                return Err(format!("Сочетание {key} занято"));
            }
            added.push(*key);
        }
        for (_, key) in &self.keys {
            if !keys.iter().any(|(_, k)| k == key) {
                let _ = g.unregister(*key);
            }
        }
        self.keys = keys;
        Ok(json!(true))
    }
    pub fn update(&mut self, v: &Value) {
        let Some(icon) = self.tray.as_ref() else {
            return;
        };
        let now = tray_view(v);
        if self.last != now {
            let _ = icon.set_tooltip(Some(status(&now).tooltip));
            icon.set_menu(Some(Box::new(menu(&now))));
            self.last = now;
        }
    }
}
impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.bind(&Value::Null);
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn tray_shows_artist_only_with_a_public_title() {
        use super::{status, tray_view};
        use serde_json::json;
        let mut v = json!({"status":"playing","canPause":true,"private":false,"en":true,
            "title":"Test","artist":"One & Two","line":"Do not show","canNext":true});
        let public = tray_view(&v);
        let item = status(&public);
        assert_eq!(item.tooltip, "Luma · Playing · Test — One & Two");
        assert_eq!(item.text, "Playing · Test — One && Two");
        assert!(item.next);
        v["private"] = json!(true);
        v["canNext"] = json!(false);
        let hidden = tray_view(&v);
        assert_eq!(hidden["title"], "");
        assert_eq!(status(&hidden).tooltip, "Luma · Playing · Private mode");
        assert!(!status(&hidden).next);
        v["private"] = json!(false);
        v["artist"] = json!("");
        assert_eq!(tray_view(&v)["title"], "Test");
    }

    #[test]
    fn rejects_conflicts_before_unregistering() {
        use serde_json::json;
        assert!(super::parse(&json!({"like":"Ctrl+Shift+L","toggle":"Ctrl+Shift+L"})).is_err());
        assert!(super::parse(&json!({"next":"A"})).is_err());
        assert_eq!(
            super::parse(&json!({"next":"Ctrl+Shift+N"})).unwrap().len(),
            1
        );
    }
}
