//! Paired-device storage in `$XDG_CONFIG_HOME/microleaf/devices.json` (mode 0600).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::api::{API_PORT, Nanoleaf};

pub fn config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"),
    }
    .join("microleaf")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub host: String,
    pub token: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub model: String,
}

fn default_port() -> u16 {
    API_PORT
}

impl Device {
    pub fn client(&self) -> Nanoleaf {
        Nanoleaf::new(&self.host, &self.token, self.port)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    default: Option<String>,
    #[serde(default)]
    devices: Vec<Device>,
}

#[derive(Debug)]
pub struct Store {
    pub path: PathBuf,
    pub default: Option<String>,
    pub devices: Vec<Device>,
}

impl Store {
    pub fn open_default() -> std::io::Result<Store> {
        Store::open(config_dir().join("devices.json"))
    }

    pub fn open(path: PathBuf) -> std::io::Result<Store> {
        let file: File = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map_err(std::io::Error::other)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => File::default(),
            Err(e) => return Err(e),
        };
        Ok(Store { path, default: file.default, devices: file.devices })
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let file = File { default: self.default.clone(), devices: self.devices.clone() };
        let tmp = self.path.with_extension(format!("{}.tmp", std::process::id()));
        {
            let mut f = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
            f.write_all(serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?.as_bytes())?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &self.path)
    }

    /// Look up by host or name; `None` means the default (or first) device.
    pub fn get(&self, key: Option<&str>) -> Option<&Device> {
        match key.or(self.default.as_deref()) {
            Some(k) => self.devices.iter().find(|d| d.host == k || d.name == k),
            None => self.devices.first(),
        }
    }

    pub fn upsert(&mut self, dev: Device) -> std::io::Result<()> {
        self.devices.retain(|d| d.host != dev.host);
        if self.default.as_deref().is_none_or(|k| !self.devices.iter().any(|d| d.host == k || d.name == k)) {
            self.default = Some(dev.host.clone());
        }
        self.devices.push(dev);
        self.save()
    }

    pub fn set_default(&mut self, host: &str) -> std::io::Result<()> {
        self.default = Some(host.to_string());
        self.save()
    }

    pub fn remove(&mut self, key: &str) -> std::io::Result<bool> {
        let Some(pos) = self.devices.iter().position(|d| d.host == key || d.name == key) else { return Ok(false) };
        let dev = self.devices.remove(pos);
        if self.default.as_deref().is_some_and(|k| k == dev.host || k == dev.name) {
            self.default = self.devices.first().map(|d| d.host.clone());
        }
        self.save()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn roundtrip_and_permissions() {
        let dir = std::env::temp_dir().join(format!("microleaf-store-{}", std::process::id()));
        let path = dir.join("devices.json");
        let mut s = Store::open(path.clone()).unwrap();
        s.upsert(Device {
            name: "A".into(),
            host: "10.0.0.2".into(),
            token: "tok".into(),
            port: 16021,
            model: "".into(),
        })
        .unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Store::open(path.clone()).unwrap().get(None).unwrap().token, "tok");
        assert!(s.remove("A").unwrap());
        assert!(s.get(None).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_python_era_file() {
        let text = r#"{"default": "h", "devices": [{"name": "N", "host": "h", "token": "t", "port": 16021, "model": "NL42"}]}"#;
        let f: File = serde_json::from_str(text).unwrap();
        assert_eq!(f.devices[0].model, "NL42");
    }
}
