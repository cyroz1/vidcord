use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{mpsc::Sender, Arc},
};

pub enum Event {
    Open(Vec<PathBuf>),
    #[cfg(windows)]
    Pasted(u64, Result<tempfile::NamedTempFile, String>),
    Setup,
    Installed(crate::encoders::FfmpegInstallResult),
    Sent(Result<(), String>),
    Update(Result<Value, String>),
    Scan(u64, String),
    Snapshot(Result<String, String>),
    Encoders(Vec<(String, String)>, String),
    Imported(u64, Vec<(PathBuf, Arc<Value>)>, String),
    Keys(u64, Result<Arc<Value>, String>),
    Progress(Value),
    Published(Result<Vec<PathBuf>, String>),
    Finished(Result<Vec<PathBuf>, String>),
    Message(String),
    Info(String),
}
#[derive(Clone)]
pub struct AppHandle(pub Sender<Event>, pub egui::Context);
impl AppHandle {
    pub fn send(&self, event: Event) {
        if self.0.send(event).is_ok() {
            self.1.request_repaint()
        }
    }
    pub fn emit(
        &self,
        name: &str,
        payload: impl serde::Serialize,
    ) -> Result<(), serde_json::Error> {
        if name.ends_with("-progress") {
            self.send(Event::Progress(serde_json::to_value(payload)?))
        }
        Ok(())
    }
}
