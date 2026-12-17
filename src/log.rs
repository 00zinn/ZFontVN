use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "windows")]
fn local_offset_seconds() -> i64 {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SYSTEM\\CurrentControlSet\\Control\\TimeZoneInformation")
            .and_then(|k| k.get_value::<u32, _>("ActiveTimeBias"))
            .map(|bias| -(bias as i32 as i64) * 60)
            .unwrap_or(0)
    })
}

#[cfg(not(target_os = "windows"))]
fn local_offset_seconds() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| 0)
}

pub fn current_hms() -> String {
    let utc = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let secs = (utc + local_offset_seconds()).rem_euclid(86400);
    format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
}

#[derive(Default, Clone)]
pub struct Logger {
    lines: Vec<String>,
    dirty_scroll: bool,
}

impl Logger {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            dirty_scroll: false,
        }
    }

    pub fn push(&mut self, level: &str, msg: impl AsRef<str>) {
        let line = format!("[{}] [{}] {}", current_hms(), level, msg.as_ref());
        self.lines.push(line);
        self.dirty_scroll = true;
    }

    pub fn info(&mut self, msg: impl AsRef<str>) {
        self.push("INFO", msg);
    }

    pub fn warn(&mut self, msg: impl AsRef<str>) {
        self.push("WARN", msg);
    }

    pub fn err(&mut self, msg: impl AsRef<str>) {
        self.push("ERR", msg);
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.dirty_scroll = false;
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn take_dirty_scroll(&mut self) -> bool {
        let d = self.dirty_scroll;
        self.dirty_scroll = false;
        d
    }

    pub fn full_text(&self) -> String {
        self.lines.join("\n")
    }
}
