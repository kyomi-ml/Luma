//! Status is driven by actual transitions in the profile opener. Fast
//! launches skip the caption, and enumerating devices never blocks the UI.
use crate::kit::english;
use std::time::{Duration, Instant};

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Stage {
    #[default]
    Profile,
    Library,
    Restore,
    Output,
}
pub(crate) struct Progress {
    since: Instant,
    stage: Stage,
    device_ticket: Option<u64>,
}
impl Default for Progress {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            stage: Stage::Profile,
            device_ticket: None,
        }
    }
}
impl Progress {
    pub fn stage(&mut self, phase: &str) {
        self.stage = match phase {
            "mount" => Stage::Library,
            "restore" => Stage::Restore,
            _ => return,
        };
    }
    pub fn enumerating(&mut self, request: Option<u64>) {
        self.stage = Stage::Output;
        self.since = Instant::now();
        self.device_ticket = request;
    }
    pub fn device_pending(&mut self, request: Option<u64>) -> bool {
        if request != self.device_ticket {
            self.device_ticket = None;
        }
        self.device_ticket.is_some()
    }
    pub fn text(&self) -> Option<&'static str> {
        self.at(self.since.elapsed(), english())
    }
    fn at(&self, elapsed: Duration, en: bool) -> Option<&'static str> {
        let (ms, ru) = match self.stage {
            Stage::Profile => (450, "Открываем профиль…"),
            Stage::Library => (450, "Открываем медиатеку…"),
            Stage::Restore => (450, "Восстанавливаем очередь…"),
            Stage::Output if self.device_ticket.is_some() => (1500, "Определяем аудиовыход…"),
            Stage::Output => return None,
        };
        (elapsed >= Duration::from_millis(ms)).then(|| crate::localization::label(ru, en))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_start_skips_the_caption_and_device_check_expires() {
        let mut p = Progress::default();
        assert_eq!(p.at(Duration::from_millis(449), false), None);
        assert_eq!(
            p.at(Duration::from_millis(450), true),
            Some("Opening your profile…")
        );
        p.stage("mount");
        assert_eq!(
            p.at(Duration::from_millis(451), true),
            Some("Opening library…")
        );
        p.stage("restore");
        assert_eq!(
            p.at(Duration::from_millis(452), true),
            Some("Restoring your queue…")
        );
        p.enumerating(Some(31));
        assert_eq!(p.at(Duration::from_millis(1499), true), None);
        assert_eq!(
            p.at(Duration::from_millis(1500), true),
            Some("Checking audio output…")
        );
        assert!(!p.device_pending(Some(32)));
        assert_eq!(p.at(Duration::from_secs(8), false), None);
    }
}
