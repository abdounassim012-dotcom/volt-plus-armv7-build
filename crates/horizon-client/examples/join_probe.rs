//! Join a real server through the client's own connection path and report what
//! happens: `join_probe host:port`.
use horizon_client::net::{Event, Session};
use horizon_protocol::{packets::configuration as cfg, text::Language};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let addr = a.get(1).cloned().unwrap_or_else(|| "127.0.0.1:25565".into());
    let session = Session::connect(
        &addr,
        "HorizonProbe",
        None,
        cfg::ClientInformation::new(8),
        Arc::new(Language::new()),
        PathBuf::new(),
    );
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        for e in session.poll() {
            match e {
                Event::Status(s) => println!("status: {s}"),
                Event::Joined { name, .. } => { println!("JOINED as {name}"); return; }
                Event::Disconnected { reason, .. } => { println!("DISCONNECTED: {reason}"); return; }
                Event::DecodeError(s) => println!("decode error: {s}"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("timeout: neither joined nor disconnected");
}
