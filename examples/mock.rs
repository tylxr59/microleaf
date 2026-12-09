//! Run the fake Shapes controller used by the tests:
//! `cargo run --example mock [port]` (token printed on start).

#[path = "../tests/common/mod.rs"]
mod common;

fn main() {
    let port = std::env::args().nth(1).unwrap_or_else(|| "16021".into());
    let mock = common::Mock::start_on(&format!("127.0.0.1:{port}"));
    println!("mock Nanoleaf on http://127.0.0.1:{}  token={}  udp={}", mock.port, common::TOKEN, mock.udp_port);
    loop {
        std::thread::park();
    }
}
