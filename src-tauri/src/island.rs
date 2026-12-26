use tauri::{LogicalSize, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

pub struct Frame {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    monitor: Option<Monitor>,
    maximized: bool,
    fullscreen: bool,
    pinned: bool,
}

// Scale relative to the old work area, including negative secondary-screen coordinates.
// If that screen has gone away, keep the full window inside the remaining work area.
fn fit_axis(
    position: i32,
    size: u32,
    old_origin: i32,
    origin: i32,
    available: u32,
    minimum: u32,
    ratio: f64,
) -> (i32, u32) {
    let desired = (size as f64 * ratio).round() as u32;
    let size = desired.max(minimum).min(available);
    let offset = ((position as f64 - old_origin as f64) * ratio).round() as i64;
    let position = i64::from(origin) + offset.clamp(0, i64::from(available - size));
    (
        position.clamp(i32::MIN.into(), i32::MAX.into()) as i32,
        size,
    )
}

fn screen(w: &WebviewWindow) -> Option<Monitor> {
    w.current_monitor()
        .ok()
        .flatten()
        .or_else(|| w.primary_monitor().ok().flatten())
}

impl Frame {
    pub fn enter(w: &WebviewWindow) -> tauri::Result<Self> {
        let pinned = w.is_always_on_top()?;
        let fullscreen = w.is_fullscreen()?;
        if fullscreen {
            w.set_fullscreen(false)?;
        }
        let maximized = w.is_maximized()?;
        if maximized {
            w.unmaximize()?;
        }
        let frame = Self {
            position: w.outer_position()?,
            size: w.inner_size()?,
            monitor: screen(w),
            maximized,
            fullscreen,
            pinned,
        };
        let open = || -> tauri::Result<()> {
            let size = LogicalSize::new(520, 96);
            w.set_min_size(Some(LogicalSize::new(360, 88)))?;
            w.set_size(size)?;
            if let Some(monitor) = &frame.monitor {
                let area = monitor.work_area();
                let scale = monitor.scale_factor();
                let physical = size.to_physical::<u32>(scale);
                let x = area.size.width.saturating_sub(physical.width) / 2;
                let y = ((14.0 * scale).round() as u32)
                    .min(area.size.height.saturating_sub(physical.height));
                w.set_position(PhysicalPosition::new(
                    area.position.x.saturating_add_unsigned(x),
                    area.position.y.saturating_add_unsigned(y),
                ))?;
            }
            w.set_always_on_top(true)
        };
        if let Err(error) = open() {
            let _ = frame.restore(w);
            return Err(error);
        }
        Ok(frame)
    }

    pub fn restore(&self, w: &WebviewWindow) -> tauri::Result<()> {
        let saved_name = self.monitor.as_ref().and_then(|m| m.name());
        let target = saved_name
            .and_then(|name| {
                w.available_monitors()
                    .ok()?
                    .into_iter()
                    .find(|m| m.name() == Some(name))
            })
            .or_else(|| screen(w));
        let mut size = self.size;
        let mut position = self.position;
        let default_min = LogicalSize::new(870, 600);
        if w.is_maximized()? {
            w.unmaximize()?;
        }
        if let Some(current) = &target {
            let old = self.monitor.as_ref().unwrap_or(current);
            let area = current.work_area();
            let origin = old.work_area().position;
            let ratio = current.scale_factor() / old.scale_factor();
            let mut min = default_min.to_physical::<u32>(current.scale_factor());
            min.width = min.width.min(area.size.width);
            min.height = min.height.min(area.size.height);
            (position.x, size.width) = fit_axis(
                position.x,
                size.width,
                origin.x,
                area.position.x,
                area.size.width,
                min.width,
                ratio,
            );
            (position.y, size.height) = fit_axis(
                position.y,
                size.height,
                origin.y,
                area.position.y,
                area.size.height,
                min.height,
                ratio,
            );
            w.set_position(position)?;
            w.set_min_size(Some(min))?;
        } else {
            w.set_position(position)?;
            w.set_min_size(Some(default_min))?;
        }
        w.set_size(size)?;
        w.set_always_on_top(self.pinned)?;
        if self.maximized {
            w.maximize()?;
        }
        if self.fullscreen {
            w.set_fullscreen(true)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::fit_axis;

    #[test]
    fn screen_layout_and_scaling() {
        assert_eq!(fit_axis(45, 1330, 0, 0, 1920, 870, 1.0), (45, 1330));
        assert_eq!(
            fit_axis(-1800, 1200, -1920, 0, 2560, 1088, 1.25),
            (150, 1500)
        );
        assert_eq!(
            fit_axis(1000, 1400, 0, -1280, 1280, 870, 1.0),
            (-1280, 1280)
        );
        assert_eq!(fit_axis(-2000, 250, -1920, 40, 740, 600, 1.0), (40, 600));
        assert_eq!(fit_axis(800, 900, 0, 0, 720, 870, 1.0), (0, 720));
    }
}
