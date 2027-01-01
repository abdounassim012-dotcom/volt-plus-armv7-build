//! Send one configuration-phase client_information with chosen field values and
//! report what the server answers. Usage:
//!   joininfo_probe host:port lang chatvis view
use horizon_protocol::{
    PROTOCOL_VERSION,
    connection::Connection,
    packets::{Empty, configuration as cfg, handshake, login},
    servers::parse_address,
};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().collect();
    let (host, port) = parse_address(a.get(1).map_or("127.0.0.1:25565", String::as_str)).ok_or("bad address")?;
    let lang = a.get(2).cloned().unwrap_or_else(|| "en_us".into());
    let chatvis: i32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
    let view: i8 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(8);
    let model: u8 = a.get(6).and_then(|s| s.parse().ok()).unwrap_or(0x7F);
    let listing: bool = a.get(7).map(|s| s != "0").unwrap_or(true);
    let particles: i32 = a.get(8).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut c = Connection::connect(&host, port, Duration::from_secs(5))?;
    c.send(&handshake::Serverbound::Intention(handshake::Intention {
        protocol: PROTOCOL_VERSION, host: host.clone(), port, intent: handshake::LOGIN,
    }).encode())?;
    let name = "HorizonProbe";
    c.send(&login::Serverbound::Hello(login::ServerHello {
        name: name.into(), uuid: horizon_protocol::crypto::offline_uuid(name),
    }).encode())?;
    loop {
        let (id, payload) = c.recv()?;
        match login::Clientbound::decode(id, &payload)? {
            login::Clientbound::Compression(p) => { println!("threshold {}", p.threshold); c.set_compression(p.threshold) }
            login::Clientbound::LoginFinished(_) => { c.send(&login::Serverbound::LoginAcknowledged(Empty).encode())?; break }
            login::Clientbound::Disconnect(p) => { println!("LOGIN DISCONNECT: {}", p.reason_json); return Ok(()) }
            _ => {}
        }
    }
    let mut info = cfg::ClientInformation::new(view);
    info.language = lang.clone();
    info.chat_visibility = chatvis;
    info.model_customisation = model;
    info.allows_listing = listing;
    info.particle_status = particles;
    println!("sending lang={lang:?} ({}) chatvis={chatvis} view={view} model={model:#x} listing={listing} particles={particles}", lang.len());
    c.send(&cfg::Serverbound::ClientInformation(info).encode())?;
    if a.get(5).is_some() {
        let mut w = horizon_protocol::buf::Writer::new();
        w.string("horizon");
        c.send(&cfg::Serverbound::CustomPayload(cfg::CustomPayload { channel: "minecraft:brand".into(), data: w.data }).encode())?;
        println!("sent brand payload too");
    }
    c.reader.set_read_timeout(Some(Duration::from_secs(6)))?;
    match c.recv() {
        Ok((id, payload)) => {
            match cfg::Clientbound::decode(id, &payload) {
                Ok(cfg::Clientbound::Disconnect(p)) => println!("DISCONNECT: {:?}", p.reason),
                Ok(other) => println!("OK: got {} after client_information", horizon_protocol::ids::name(horizon_protocol::State::Configuration, horizon_protocol::Direction::Clientbound, other.id()).unwrap_or("?")),
                Err(e) => println!("OK-ish: id {id} {} bytes, decode error {e}", payload.len()),
            }
        }
        Err(e) => println!("READ ERROR: {e}"),
    }
    Ok(())
}
