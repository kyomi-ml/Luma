use super::{Command, Snapshot};
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Shell::{
                ITaskbarList3, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED,
                THBN_CLICKED, THUMBBUTTON, TaskbarList,
            },
            WindowsAndMessaging::{CreateIcon, DestroyIcon, HICON, RegisterWindowMessageW},
        },
    },
    core::{Error, Result, w},
};

const FIRST: u32 = 0x3f31;
pub(super) fn command(wparam: usize) -> Option<Command> {
    if (wparam >> 16) & 0xffff != THBN_CLICKED as usize {
        return None;
    }
    match (wparam as u32 & 0xffff).checked_sub(FIRST)? {
        0 => Some(Command::Previous),
        1 => Some(Command::Toggle),
        2 => Some(Command::Next),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    Previous,
    Play,
    Pause,
    Next,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub icon: Shape,
    pub tip: &'static str,
    pub enabled: bool,
}
pub(super) fn buttons(view: &Snapshot) -> [Key; 3] {
    let label = |ru, en| if view.en { en } else { ru };
    [
        Key {
            icon: Shape::Previous,
            tip: label("Предыдущий трек", "Previous track"),
            enabled: view.can_previous,
        },
        if view.can_pause {
            Key {
                icon: Shape::Pause,
                tip: label("Пауза", "Pause"),
                enabled: true,
            }
        } else {
            Key {
                icon: Shape::Play,
                tip: label("Воспроизвести", "Play"),
                enabled: view.can_play,
            }
        },
        Key {
            icon: Shape::Next,
            tip: label("Следующий трек", "Next track"),
            enabled: view.can_next,
        },
    ]
}

// A silver glyph with a dark one-pixel edge remains legible over either
// Explorer theme. Four samples per axis, premultiplied BGRA, bottom-up rows.
const SIDE: usize = 32;
fn inside(shape: Shape, x: f32, y: f32) -> bool {
    let d = (y - 16.0).abs();
    match shape {
        Shape::Pause => d <= 9.0 && ((9.0..=14.0).contains(&x) || (18.0..=23.0).contains(&x)),
        Shape::Play => (9.0..=25.0).contains(&x) && d <= (25.0 - x) * 0.63,
        Shape::Previous => inside(Shape::Next, 32.0 - x, y),
        Shape::Next => {
            ((7.0..=21.0).contains(&x) && d <= (21.0 - x) * 0.64)
                || ((21.0..=25.0).contains(&x) && d <= 9.0)
        }
    }
}
pub(super) fn pixels(icon: Shape) -> Vec<u8> {
    let mut image = Vec::with_capacity(SIDE * SIDE * 4);
    for row in (0..SIDE).rev() {
        for col in 0..SIDE {
            let (mut color, mut alpha) = (0u32, 0u32);
            for s in 0..16 {
                let x = col as f32 + (s % 4) as f32 * 0.25 + 0.125;
                let y = row as f32 + (s / 4) as f32 * 0.25 + 0.125;
                if inside(icon, x, y) {
                    color += 244;
                    alpha += 255;
                } else if inside(icon, x - 1., y)
                    || inside(icon, x + 1., y)
                    || inside(icon, x, y - 1.)
                    || inside(icon, x, y + 1.)
                {
                    color += 24;
                    alpha += 215;
                }
            }
            let c = (color / 16) as u8;
            image.extend_from_slice(&[c, c, c, (alpha / 16) as u8]);
        }
    }
    image
}

struct Icon(HICON);
impl Icon {
    fn new(shape: Shape) -> Result<Self> {
        let data = pixels(shape);
        let mut mask = [0u8; SIDE * SIDE / 8];
        for (i, pixel) in data.chunks_exact(4).enumerate() {
            if pixel[3] == 0 {
                mask[i / 8] |= 0x80 >> (i % 8);
            }
        }
        // SAFETY: CreateIcon copies both buffers. The 1-bpp AND and 32-bpp
        // XOR rows have DWORD-aligned widths and contain exactly 32 rows.
        unsafe {
            CreateIcon(
                None,
                SIDE as i32,
                SIDE as i32,
                1,
                32,
                mask.as_ptr(),
                data.as_ptr(),
            )
            .map(Self)
        }
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: this wrapper uniquely owns a non-shared HICON from CreateIcon.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}
pub(super) struct Toolbar {
    hwnd: HWND,
    pub created: u32,
    ready: bool,
    icons: [Icon; 4],
    taskbar: Option<ITaskbarList3>,
    installed: Option<[Key; 3]>,
}
impl Toolbar {
    pub fn new(hwnd: HWND) -> Result<Self> {
        // SAFETY: the string is a static, null-terminated UTF-16 literal.
        let created = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        if created == 0 {
            return Err(Error::from_thread());
        }
        let icons = [
            Icon::new(Shape::Previous)?,
            Icon::new(Shape::Play)?,
            Icon::new(Shape::Pause)?,
            Icon::new(Shape::Next)?,
        ];
        Ok(Self {
            hwnd,
            created,
            ready: false,
            icons,
            taskbar: None,
            installed: None,
        })
    }
    pub fn added(&self) -> bool {
        self.installed.is_some() && self.taskbar.is_some()
    }
    pub fn created(&mut self, view: &Snapshot) {
        // A new Explorer instance or a hide/restore cycle creates a fresh
        // taskbar button. Register precisely one full set for each lifetime.
        self.taskbar = None;
        self.installed = None;
        self.ready = true;
        self.update(view);
    }
    pub fn update(&mut self, view: &Snapshot) {
        if !self.ready {
            return;
        }
        let keys = buttons(view);
        if self.added() && self.installed == Some(keys) {
            return;
        }
        let mut buttons = [THUMBBUTTON::default(); 3];
        for (i, key) in keys.iter().enumerate() {
            let mut item = THUMBBUTTON {
                dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
                iId: FIRST + i as u32,
                dwFlags: if key.enabled {
                    THBF_ENABLED
                } else {
                    THBF_DISABLED
                },
                hIcon: self.icons[key.icon as usize].0,
                ..Default::default()
            };
            for (dest, ch) in item.szTip.iter_mut().take(259).zip(key.tip.encode_utf16()) {
                *dest = ch
            }
            buttons[i] = item;
        }
        if self.commit(&buttons).is_ok() {
            self.installed = Some(keys);
        } else {
            self.taskbar = None;
        }
    }
    fn commit(&mut self, buttons: &[THUMBBUTTON; 3]) -> Result<()> {
        // SAFETY: startup, Shell messages and updates run exclusively on the
        // HWND's COM apartment. Icons outlive the toolbar, arrays are copied.
        unsafe {
            let api = if let Some(api) = self.taskbar.as_ref() {
                api.clone()
            } else {
                let api: ITaskbarList3 =
                    CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
                api.HrInit()?;
                self.taskbar = Some(api.clone());
                api
            };
            // A failed update invalidates the COM connection, not the set of
            // button IDs already registered for this taskbar button lifetime.
            if self.installed.is_some() {
                api.ThumbBarUpdateButtons(self.hwnd, buttons)
            } else {
                api.ThumbBarAddButtons(self.hwnd, buttons)
            }
        }
    }
}
