//! Transport-independent preview state. The host owns the sole media handle.
//! Replies must carry their generation. There is no URL or path in the state.
use crate::{Result, marker, preview_start, util::*};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const STALL_MS: i64 = 15_000;
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Finished,
    Offline,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preview {
    generation: u64,
    phase: Phase,
    volume: f64,
    rate: f64,
    start: f64,
    full: bool,
    media: bool,
    deadline: Option<i64>,
}
impl Default for Preview {
    fn default() -> Self {
        Self {
            generation: 0,
            phase: Phase::Idle,
            volume: 0.,
            rate: 1.,
            start: 0.,
            full: false,
            media: false,
            deadline: None,
        }
    }
}
impl Preview {
    pub fn generation(&self) -> u64 {
        self.generation
    }
    fn advance(&mut self) {
        self.generation = (self.generation % 9_007_199_254_740_990) + 1;
    }
    fn clear(&mut self, commands: &mut Vec<Value>) {
        if self.media || self.phase == Phase::Loading {
            commands.push(json!({"name":"stop","generation":self.generation}));
        }
        self.advance();
        self.media = false;
        self.deadline = None;
        self.phase = Phase::Idle;
    }
    fn fail(&mut self, commands: &mut Vec<Value>) {
        self.clear(commands);
        self.phase = Phase::Offline;
    }
    fn controls(&self) -> Value {
        json!({"name":"adjust","generation":self.generation,"volume":number(self.volume),"rate":number(self.rate)})
    }
    fn start(&mut self, event: &Value, at: i64, commands: &mut Vec<Value>) -> Result<()> {
        if event["resume"] == true && self.media && self.phase == Phase::Paused {
            self.phase = Phase::Loading;
            self.deadline = Some(at.saturating_add(STALL_MS));
            commands.push(json!({"name":"resume","generation":self.generation}));
            return Ok(());
        }
        let track = &event["track"];
        if !track.is_object() || truth(&track["unavailable"]) {
            return Err("Нет доступа к записи".into());
        }
        let (name, args) = if truth(&track["file"]) {
            let key = text(&track["file"]);
            if !file_key(key) || key.starts_with("cloud-") {
                return Err("Файл недоступен".into());
            }
            ("fileUrl", json!([key]))
        } else {
            if !(track["id"].is_string() || track["id"].is_u64())
                || !public_id(&string(&track["id"]))
            {
                return Err("Некорректный трек".into());
            }
            let quality = if truth(&track["quality"]) {
                &track["quality"]
            } else {
                &event["quality"]
            };
            (
                "stream",
                json!([track["id"], truth(&track["audio"]), quality]),
            )
        };
        self.clear(commands);
        self.full = truth(&event["full"]);
        self.start = if self.full {
            0.
        } else {
            preview_start(num(&track["seconds"]), &event["analyses"][marker(track)])
        };
        self.phase = Phase::Loading;
        self.deadline = Some(at.saturating_add(STALL_MS));
        commands.push(json!({"name":name,"args":args,"generation":self.generation}));
        Ok(())
    }
    /// Commands are ephemeral. A stream or fileUrl response is held by the
    /// host until a matching 'ready' action, and discarded on a stale reply.
    pub fn apply(&mut self, event: &Value) -> Result<Value> {
        let op = text(&event["op"]);
        let at = now(&event["now"]);
        let mut commands = Vec::new();
        let stale = !matches!(op, "play" | "pause" | "stop" | "adjust" | "tick")
            && event["generation"].as_u64() != Some(self.generation);
        if !stale {
            match op {
                "play" => self.start(event, at, &mut commands)?,
                "stop" => self.clear(&mut commands),
                "pause" => {
                    if !self.media || self.phase == Phase::Loading {
                        self.clear(&mut commands);
                    } else {
                        commands.push(json!({"name":"pause","generation":self.generation}));
                    }
                    self.deadline = None;
                    self.phase = Phase::Paused;
                }
                "adjust" => {
                    self.volume = event["volume"].as_f64().unwrap_or_default().clamp(0., 1.);
                    self.rate = event["rate"].as_f64().unwrap_or(1.).clamp(0.5, 2.);
                    if self.media {
                        commands.push(self.controls());
                    }
                }
                "ready" if self.phase == Phase::Loading && !self.media => {
                    self.media = true;
                    self.deadline = Some(at.saturating_add(STALL_MS));
                    commands.push(json!({"name":"play","generation":self.generation,
                        "start":number(self.start),"volume":number(self.volume),"rate":number(self.rate),
                        "end":(!self.full).then(||number(self.start+30.))}));
                }
                "waiting"
                    if self.media && matches!(self.phase, Phase::Loading | Phase::Playing) =>
                {
                    self.phase = Phase::Loading;
                    self.deadline = Some(at.saturating_add(STALL_MS));
                }
                "playing" if self.media && self.phase == Phase::Loading => {
                    self.phase = Phase::Playing;
                    self.deadline = None;
                }
                "time" | "ended"
                    if self.media
                        && matches!(self.phase, Phase::Playing | Phase::Loading)
                        && (op == "ended"
                            || !self.full && num(&event["currentTime"]) >= self.start + 30.) =>
                {
                    commands.push(json!({"name":"pause","generation":self.generation}));
                    self.deadline = None;
                    self.phase = Phase::Finished;
                }
                "error" if self.phase != Phase::Idle => self.fail(&mut commands),
                "tick" if self.deadline.is_some_and(|until| at >= until) => {
                    self.fail(&mut commands)
                }
                "tick" | "error" | "ready" | "waiting" | "playing" | "time" | "ended" => {}
                _ => return Err("Нет команды предпросмотра".into()),
            }
        }
        Ok(json!({"state":self,"commands":commands,"stale":stale}))
    }
}
pub fn discovery_audio(state: &Value, action: &Value) -> Result<Value> {
    let mut preview: Preview = if state.is_null() {
        Preview::default()
    } else {
        serde_json::from_value(state.clone()).map_err(|_| "Откройте предпросмотр заново.")?
    };
    preview.volume = preview.volume.clamp(0., 1.);
    preview.rate = preview.rate.clamp(0.5, 2.);
    preview.apply(action)
}
