//! Save only ordinary, restored bounds. All math is in physical monitor
//! coordinates; DPI conversion uses offsets from the work area, not (0, 0).
pub mod native;
use crate::Ui;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;
use tauri::{Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Bounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Screen {
    id: String,
    scale: f64,
    area: Bounds,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    screen: Screen,
    bounds: Bounds,
}

#[derive(Default)]
pub struct Persistence {
    changes: AtomicU64,
    scheduled: AtomicBool,
    scale_changed: AtomicBool,
    last: Mutex<Option<Saved>>,
}

impl From<&Monitor> for Screen {
    fn from(m: &Monitor) -> Self {
        let work = m.work_area();
        Self {
            id: m.name().cloned().unwrap_or_default(),
            scale: m.scale_factor(),
            area: Bounds {
                x: work.position.x,
                y: work.position.y,
                width: work.size.width,
                height: work.size.height,
            },
        }
    }
}

impl Screen {
    fn valid(&self) -> bool {
        (0.5..=8.).contains(&self.scale) && self.area.width > 0 && self.area.height > 0
    }

    fn minimum(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(
            ((870. * self.scale).round() as u32).min(self.area.width),
            ((600. * self.scale).round() as u32).min(self.area.height),
        )
    }
}

fn placement(previous: Option<&Saved>, screens: &[Screen], primary: &Screen) -> Option<Saved> {
    let previous =
        previous.filter(|s| s.screen.valid() && s.bounds.width > 0 && s.bounds.height > 0);
    let known = previous.and_then(|old| {
        screens.iter().find(|s| {
            s.valid()
                && (if old.screen.id.is_empty() {
                    s.area == old.screen.area
                } else {
                    s.id == old.screen.id
                })
        })
    });
    let screen = known
        .or_else(|| primary.valid().then_some(primary))
        .or_else(|| screens.iter().find(|s| s.valid()))?;
    let min = screen.minimum();
    let area = screen.area;
    let axis =
        |origin: i32, space: u32, minimum: u32, default: f64, old: Option<(i32, i32, u32, f64)>| {
            let logical_size = old.map_or(default, |(_, _, length, dpi)| f64::from(length) / dpi);
            let size = ((logical_size * screen.scale).round() as u32).clamp(minimum, space);
            let remaining = space - size;
            let offset = if let Some((start, pos, _, dpi)) = old
                && known.is_some()
            {
                (((f64::from(pos) - f64::from(start)) * screen.scale / dpi).round() as u32)
                    .min(remaining)
            } else {
                remaining / 2
            };
            (origin.saturating_add_unsigned(offset), size)
        };
    let (x, width) = axis(
        area.x,
        area.width,
        min.width,
        1330.,
        previous.map(|s| (s.screen.area.x, s.bounds.x, s.bounds.width, s.screen.scale)),
    );
    let (y, height) = axis(
        area.y,
        area.height,
        min.height,
        875.,
        previous.map(|s| (s.screen.area.y, s.bounds.y, s.bounds.height, s.screen.scale)),
    );
    Some(Saved {
        screen: screen.clone(),
        bounds: Bounds {
            x,
            y,
            width,
            height,
        },
    })
}

fn path(w: &WebviewWindow) -> std::path::PathBuf {
    w.app_handle()
        .state::<Ui>()
        .dir
        .with_file_name("window-v1.json")
}

fn load(file: &Path) -> Option<Saved> {
    let info = file.symlink_metadata().ok()?;
    if !info.is_file() || info.len() > 8192 {
        return None;
    }
    serde_json::from_reader(File::open(file).ok()?.take(8192)).ok()
}

fn write(file: &Path, record: &Saved, revision: u64) -> std::io::Result<()> {
    if file.symlink_metadata().is_ok_and(|info| !info.is_file()) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let temporary = file.with_extension(format!("{}-{revision}.part", std::process::id()));
    let mut out = File::create_new(&temporary)?;
    let result = (|| {
        out.write_all(&serde_json::to_vec(record)?)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&temporary, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn displays(w: &WebviewWindow) -> Vec<Screen> {
    w.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(Screen::from)
        .filter(Screen::valid)
        .collect()
}
fn apply(w: &WebviewWindow, saved: &Saved) {
    let b = saved.bounds;
    let _ = w.set_min_size(Some(saved.screen.minimum()));
    let _ = w.set_position(PhysicalPosition::new(b.x, b.y));
    let _ = w.set_size(PhysicalSize::new(b.width, b.height));
}
pub fn restore(w: &WebviewWindow) {
    let screens = displays(w);
    let first = w
        .primary_monitor()
        .ok()
        .flatten()
        .as_ref()
        .map(Screen::from);
    if let Some(main) = first.as_ref().or(screens.first())
        && let Some(saved) = placement(load(&path(w)).as_ref(), &screens, main)
    {
        apply(w, &saved);
    }
}

fn current_screen(w: &WebviewWindow) -> Option<Screen> {
    let monitor = w
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| w.primary_monitor().ok().flatten())?;
    let screen = Screen::from(&monitor);
    screen.valid().then_some(screen)
}

fn normal(w: &WebviewWindow) -> Option<Saved> {
    if w.is_minimized().ok()? || w.is_maximized().ok()? || w.is_fullscreen().ok()? {
        return None;
    }
    let screen = current_screen(w)?;
    let pos = w.outer_position().ok()?;
    let size = w.inner_size().ok()?;
    if size.width == 0 || size.height == 0 {
        return None;
    }
    Some(Saved {
        screen,
        bounds: Bounds {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        },
    })
}

// A tray window can spend hours hidden while the previous monitor disappears.
// Avoid interfering with a user's intentional partial overlap between screens.
fn accessible(b: Bounds, screens: &[Screen]) -> bool {
    screens.iter().any(|s| {
        let a = s.area;
        b.width <= a.width
            && b.height <= a.height
            && b.x.saturating_add_unsigned(b.width) > a.x.saturating_add(100)
            && b.x < a.x.saturating_add_unsigned(a.width).saturating_sub(100)
            && b.y >= a.y
            && b.y < a.y.saturating_add_unsigned(a.height).saturating_sub(40)
    })
}

pub fn ensure_accessible(w: &WebviewWindow) {
    let screens = displays(w);
    let Some(now) = normal(w) else { return };
    if accessible(now.bounds, &screens) {
        return;
    }
    if let Some(saved) = placement(Some(&now), &screens, &now.screen) {
        apply(w, &saved);
    }
}

pub fn save(w: &WebviewWindow) {
    let ui = w.app_handle().state::<Ui>();
    let state = &ui.placement;
    let revision = state.changes.load(Ordering::Acquire);
    let Some(record) = normal(w) else { return };
    if let Ok(mut last) = state.last.lock()
        && state.changes.load(Ordering::Acquire) == revision
        && last.as_ref() != Some(&record)
        && write(&path(w), &record, revision).is_ok()
    {
        *last = Some(record);
    }
}

// Read native geometry and touch disk only after the user stops dragging.
// A stream of WM_MOVE/WM_SIZE events has at most one waiting task.
pub fn changed(w: &WebviewWindow, scale_changed: bool) {
    let ui = w.app_handle().state::<Ui>();
    let state = &ui.placement;
    if scale_changed {
        state.scale_changed.store(true, Ordering::Release);
    }
    state.changes.fetch_add(1, Ordering::Release);
    if state.scheduled.swap(true, Ordering::AcqRel) {
        return;
    }
    let w = w.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let state = &w.app_handle().state::<Ui>().placement;
            let id = state.changes.load(Ordering::Acquire);
            tokio::time::sleep(Duration::from_millis(380)).await;
            if id != state.changes.load(Ordering::Acquire) {
                continue;
            }
            state.scheduled.store(false, Ordering::Release);
            if id != state.changes.load(Ordering::Acquire) {
                if state.scheduled.swap(true, Ordering::AcqRel) {
                    return;
                }
                continue;
            }
            let target = w.clone();
            let refresh_min = state.scale_changed.swap(false, Ordering::AcqRel);
            tauri::async_runtime::spawn_blocking(move || {
                if refresh_min && let Some(screen) = current_screen(&target) {
                    let _ = target.set_min_size(Some(screen.minimum()));
                }
                save(&target)
            });
            break;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(id: &str, x: i32, y: i32, width: u32, height: u32, scale: f64) -> Screen {
        Screen {
            id: id.into(),
            scale,
            area: Bounds {
                x,
                y,
                width,
                height,
            },
        }
    }

    #[test]
    fn windows_shell_placement_handles_dpi_negative_origin_and_unplugged_displays() {
        let primary = screen("main", 0, 35, 1920, 1045, 1.);
        let old = screen("external", -1920, -100, 1920, 1040, 1.);
        let saved = Saved {
            screen: old,
            bounds: Bounds {
                x: -1820,
                y: 0,
                width: 900,
                height: 630,
            },
        };
        let new = screen("external", -2560, -130, 2560, 1400, 1.5);
        let target = placement(Some(&saved), &[primary.clone(), new], &primary).unwrap();
        assert_eq!(
            target.bounds,
            Bounds {
                x: -2410,
                y: 20,
                width: 1350,
                height: 945
            }
        );
        let fallback = placement(Some(&saved), std::slice::from_ref(&primary), &primary).unwrap();
        assert_eq!(
            fallback.bounds,
            Bounds {
                x: 510,
                y: 242,
                width: 900,
                height: 630
            }
        );
        let small = screen("small", 35, 44, 1140, 700, 1.5);
        assert!(!accessible(saved.bounds, std::slice::from_ref(&primary)));
        assert!(accessible(
            saved.bounds,
            std::slice::from_ref(&saved.screen)
        ));
        assert!(!accessible(
            Bounds {
                x: 40,
                y: 50,
                width: 1200,
                height: 640
            },
            std::slice::from_ref(&small)
        ));
        assert!(accessible(
            Bounds {
                x: -50,
                y: 50,
                width: 1100,
                height: 640
            },
            std::slice::from_ref(&small)
        ));
        assert_eq!(placement(None, &[], &small).unwrap().bounds, small.area);
        let normal = screen("main", 0, 0, 1800, 1350, 1.25);
        assert_eq!(
            placement(Some(&saved), &[], &normal).unwrap().bounds.width,
            1125
        );
    }
    #[test]
    fn windows_shell_placement_rejects_bad_geometry_and_only_writes_a_fixture() {
        let invalid = screen("gone", i32::MAX, 0, 1920, 1080, 0.);
        let normal = screen("main", 12, 24, 1920, 1040, 1.);
        let old = Saved {
            screen: invalid,
            bounds: Bounds {
                x: i32::MIN,
                y: i32::MIN,
                width: 0,
                height: u32::MAX,
            },
        };
        let target = placement(Some(&old), &[], &normal).unwrap();
        assert_eq!(
            target.bounds,
            Bounds {
                x: 307,
                y: 106,
                width: 1330,
                height: 875
            }
        );
        let dir = std::env::temp_dir().join(format!("noctlume-geometry-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("fixture.json");
        write(&file, &target, 0).unwrap();
        assert_eq!(load(&file), Some(target));
        fs::write(&file, b"{").unwrap();
        assert!(load(&file).is_none());
        fs::remove_file(&file).unwrap();
        fs::remove_dir(&dir).unwrap();
    }
}
