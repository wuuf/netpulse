use netpulse::{config::Config, format, meter, net};
use std::time::{Duration, Instant};
use std::{io, thread};

fn main() -> io::Result<()> {
    let config = Config::load();
    let adapter = config.adapter.as_deref();
    let mut meter = meter::Meter::default();
    let first = net::interfaces()?;
    let addresses = net::addresses();
    for i in &first {
        let mark = if meter::is_selected(i, adapter) {
            '*'
        } else {
            ' '
        };
        let ip = addresses
            .get(&i.id)
            .map(|a| a.join(", "))
            .unwrap_or_default();
        println!("{mark} {:<10} aktiv={:<5} {ip}", i.name, i.up);
    }
    meter.update(&first, adapter, 0.0);
    let mut last = Instant::now();
    loop {
        thread::sleep(Duration::from_millis(config.interval_ms));
        let interfaces = net::interfaces()?;
        let now = Instant::now();
        let rates = meter.update(&interfaces, adapter, (now - last).as_secs_f64());
        last = now;
        println!(
            "↓ {}  ↑ {}  Session ↓ {} ↑ {}",
            format::speed(rates.down, config.unit, config.decimals),
            format::speed(rates.up, config.unit, config.decimals),
            format::amount(meter.session_down),
            format::amount(meter.session_up),
        );
    }
}
