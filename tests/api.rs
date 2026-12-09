mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use common::{Mock, TOKEN};
use microleaf::api::{self, Error, Nanoleaf};
use microleaf::plugins;

fn client(m: &Mock) -> Nanoleaf {
    let mut nl = Nanoleaf::new("127.0.0.1", TOKEN, m.port);
    nl.stream_port = m.udp_port;
    nl
}

#[test]
fn pairing() {
    let m = Mock::start();
    assert_eq!(api::pair("127.0.0.1", m.port, api::DEFAULT_TIMEOUT).unwrap(), TOKEN);
    m.state().pairing_open = false;
    assert!(matches!(api::pair("127.0.0.1", m.port, api::DEFAULT_TIMEOUT), Err(Error::PairingNotActive)));
}

#[test]
fn bad_token_and_unreachable() {
    let m = Mock::start();
    assert!(matches!(Nanoleaf::new("127.0.0.1", "nope", m.port).info(), Err(Error::Unauthorized)));
    let dead = Nanoleaf::with_timeout("127.0.0.1", TOKEN, 1, Duration::from_secs(1));
    assert!(matches!(dead.info(), Err(Error::Unreachable { .. })));
}

#[test]
fn state_changes() {
    let m = Mock::start();
    let nl = client(&m);
    nl.set_power(false).unwrap();
    nl.set_brightness(150, None).unwrap();
    nl.set_hsb(Some(400), Some(55), None).unwrap();
    {
        let st = m.state();
        assert!(!st.on);
        assert_eq!((st.brightness, st.hue, st.sat), (100, 40, 55));
    }
    nl.set_ct(2700).unwrap();
    assert_eq!(nl.info().unwrap()["state"]["colorMode"], "ct");
}

#[test]
fn effects_roundtrip() {
    let m = Mock::start();
    let nl = client(&m);
    assert!(nl.effects_list().unwrap().contains(&"Prism".to_string()));
    nl.select_effect("Prism").unwrap();
    assert_eq!(nl.current_effect().unwrap(), "Prism");

    let colors = BTreeMap::from([(1001, (1, 2, 3)), (1002, (4, 5, 6))]);
    nl.add_effect(&api::static_effect("Mine", &colors, 5)).unwrap();
    let got = nl.request_effect("Mine").unwrap();
    let frames = api::parse_anim_data(got["animData"].as_str().unwrap()).unwrap();
    assert_eq!(frames[&1001], vec![((1, 2, 3), 5)]);
    nl.rename_effect("Mine", "Ours").unwrap();
    nl.delete_effect("Ours").unwrap();
    assert!(!nl.effects_list().unwrap().contains(&"Ours".to_string()));
    assert!(nl.delete_effect("Ours").is_err());
}

#[test]
fn plugin_catalog_from_device() {
    let m = Mock::start();
    let nl = client(&m);
    let cat = plugins::catalog(&nl.request_plugins(), &nl.request_all().unwrap());
    let names: Vec<_> = cat.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Flow", "Wheel"]);
    assert!(cat[1].options.iter().any(|o| o["name"] == "nColorsPerFrame"));
}

#[test]
fn layout_and_orientation() {
    let m = Mock::start();
    let nl = client(&m);
    assert_eq!(nl.layout().unwrap().lit_panels().count(), 6);
    nl.set_global_orientation(390).unwrap();
    assert_eq!(nl.layout().unwrap().global_orientation, 30.0);
    nl.identify().unwrap();
    assert_eq!(m.state().identified, 1);
}

#[test]
fn streaming() {
    let m = Mock::start();
    let nl = client(&m);
    let sock = nl.start_stream().unwrap();
    assert_eq!(m.state().displayed.as_ref().unwrap()["animType"], "extControl");
    Nanoleaf::send_frame(&sock, &BTreeMap::from([(1001, (255, 0, 0)), (1002, (0, 0, 255))]), 2).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while m.state().udp_packets.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let pkt = m.state().udp_packets.last().cloned().expect("a UDP frame");
    assert_eq!(&pkt[..10], &[0, 2, 0x03, 0xE9, 255, 0, 0, 0, 0, 2]);
}
