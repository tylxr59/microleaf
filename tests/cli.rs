mod common;

use std::path::PathBuf;
use std::process::Command;

use common::Mock;
use microleaf::api;

struct Env {
    mock: Mock,
    config: PathBuf,
}

impl Env {
    fn new(tag: &str) -> Env {
        let config = std::env::temp_dir().join(format!("microleaf-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&config);
        Env { mock: Mock::start(), config }
    }

    fn run(&self, args: &[&str]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_microleaf"))
            .args(args)
            .env("XDG_CONFIG_HOME", &self.config)
            .output()
            .expect("run microleaf");
        assert!(out.status.success(), "microleaf {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.config);
    }
}

#[test]
fn end_to_end() {
    let env = Env::new("e2e");
    let port = env.mock.port.to_string();
    assert!(env.run(&["pair", "127.0.0.1", "--port", &port, "--wait", "2"]).contains("Paired Shapes 1234"));
    assert!(env.run(&["effects"]).contains("Northern Lights"));
    env.run(&["effects", "set", "Prism"]);
    assert!(env.run(&["effects", "list"]).contains("* Prism"));
    env.run(&["color", "00ff00"]);
    assert_eq!(env.mock.state().hue, 120);
    env.run(&["paint", "--all", "ff0000", "1001=0000ff", "--save", "Blue One"]);
    {
        let st = env.mock.state();
        let data = st.effects["Blue One"]["animData"].as_str().unwrap().to_string();
        assert_eq!(api::parse_anim_data(&data).unwrap()[&1001][0].0, (0, 0, 255));
        assert_eq!(st.selected, "Blue One");
    }
    let exported: serde_json::Value = serde_json::from_str(&env.run(&["effects", "export"])).unwrap();
    assert!(exported.as_array().unwrap().iter().any(|e| e["animName"] == "Blue One"));
    // v0.1 AppImage syntax still works.
    env.run(&["cli", "off"]);
    assert!(!env.mock.state().on);
    assert!(env.run(&["info"]).contains("power=off"));
}

#[test]
fn rejects_bad_input() {
    let env = Env::new("bad");
    let out = Command::new(env!("CARGO_BIN_EXE_microleaf"))
        .args(["color", "zzz"])
        .env("XDG_CONFIG_HOME", &env.config)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_microleaf"))
        .args(["info"])
        .env("XDG_CONFIG_HOME", &env.config)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("No paired device"));
}
