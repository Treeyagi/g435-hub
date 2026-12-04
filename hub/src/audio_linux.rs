//! Linux: the G435 sink and source through `pactl` (PipeWire's pulse server or PulseAudio).
//! These are the same controls as the desktop's volume applet. One `pactl list` per second
//! at most is shared by every call; there is no peak meter, so "playing" means the sink is
//! RUNNING (some app has an open, unpaused stream).

use super::{Kind, Level};
use serde_json::Value;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_millis(900);

#[derive(Clone, Debug)]
struct Device {
    name: String,
    level: Level,
    running: bool,
}

struct Cache {
    at: Instant,
    sinks: Vec<Device>,
    sources: Vec<Device>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

pub struct Endpoint {
    kind: Kind,
    name: String,
}

pub fn init_com() {}

fn is_g435(v: &Value) -> bool {
    let props = &v["properties"];
    [&v["name"], &v["description"], &props["device.product.name"], &props["device.description"]]
        .iter()
        .filter_map(|s| s.as_str())
        .any(|s| s.contains("G435"))
}

fn parse(json: &str, skip_monitors: bool) -> Vec<Device> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    list.iter()
        .filter(|v| is_g435(v))
        .filter(|v| !skip_monitors || v["monitor_of_sink"].as_str().is_none_or(|m| m == "n/a"))
        .filter_map(|v| {
            let name = v["name"].as_str()?.to_string();
            let channels: Vec<f32> = v["volume"]
                .as_object()?
                .values()
                .filter_map(|c| c["value_percent"].as_str()?.trim_end_matches('%').parse::<f32>().ok())
                .collect();
            let volume = channels.iter().sum::<f32>() / channels.len().max(1) as f32 / 100.0;
            Some(Device {
                name,
                level: Level { volume: volume.clamp(0.0, 1.0), muted: v["mute"].as_bool().unwrap_or(false) },
                running: v["state"].as_str() == Some("RUNNING"),
            })
        })
        .collect()
}

fn pactl_json(what: &str) -> String {
    Command::new("pactl")
        .args(["-f", "json", "list", what])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn with_cache<T>(f: impl FnOnce(&Cache) -> T) -> T {
    let mut guard = CACHE.lock().unwrap();
    if guard.as_ref().is_none_or(|c| c.at.elapsed() > TTL) {
        *guard = Some(Cache {
            at: Instant::now(),
            sinks: parse(&pactl_json("sinks"), false),
            sources: parse(&pactl_json("sources"), true),
        });
    }
    f(guard.as_ref().unwrap())
}

fn invalidate() {
    *CACHE.lock().unwrap() = None;
}

fn lookup(kind: Kind, name: Option<&str>) -> Option<Device> {
    with_cache(|c| {
        let list = if kind == Kind::Headphones { &c.sinks } else { &c.sources };
        list.iter().find(|d| name.is_none_or(|n| d.name == n)).cloned()
    })
}

pub fn find(kind: Kind) -> Option<Endpoint> {
    let d = lookup(kind, None)?;
    if kind == Kind::Headphones {
        unlock_hardware_volume(&d);
    }
    Some(Endpoint { kind, name: d.name })
}

/// ALSA card number of the dongle, from /proc/asound/cards.
fn alsa_card() -> Option<u32> {
    let cards = std::fs::read_to_string("/proc/asound/cards").ok()?;
    cards.lines().find(|l| l.contains("G435")).and_then(|l| l.split_whitespace().next()?.parse().ok())
}

/// (control name, current dB) of the dongle's playback volume. The driver truncates the name
/// ("…Playback Volum"), so PipeWire does not recognise it and leaves it where the kernel put it.
fn playback_control(card: u32) -> Option<(String, f32)> {
    let out = Command::new("amixer").args(["-c", &card.to_string()]).stderr(Stdio::null()).output().ok()?;
    parse_amixer(&String::from_utf8_lossy(&out.stdout))
}

fn parse_amixer(text: &str) -> Option<(String, f32)> {
    let mut name = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Simple mixer control '") {
            let n = rest.rsplit_once("',").map(|(n, _)| n.to_string());
            name = n.filter(|n| n.contains("Playback Volum"));
        } else if let Some(n) = &name
            && line.trim_start().starts_with("Mono:")
            && let Some(db) = line.rsplit_once('[').and_then(|(_, d)| d.strip_suffix("dB]"))
        {
            return Some((n.clone(), db.parse().ok()?));
        }
    }
    None
}

/// The hardware control comes up at about -10 dB, which caps the headset below what it does on
/// Windows. Raise it to 0 dB and lower the PipeWire volume by the same amount first, so
/// nothing gets louder at that moment; the slider then reaches the headset's real maximum.
fn unlock_hardware_volume(sink: &Device) {
    let Some(card) = alsa_card() else { return };
    let Some((control, db)) = playback_control(card) else { return };
    if db > -0.5 {
        return;
    }
    // PulseAudio volume is cubic: dB = 60 * log10(v)
    let v = sink.level.volume * 10f32.powf(db / 60.0);
    let ok = Command::new("pactl")
        .args(["set-sink-volume", &sink.name, &format!("{}%", (v * 100.0).round() as u32)])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        let _ = Command::new("amixer")
            .args(["-q", "-c", &card.to_string(), "sset", &control, "100%"])
            .stderr(Stdio::null())
            .status();
    }
    invalidate();
}

impl Endpoint {
    pub fn level(&self) -> Option<Level> {
        lookup(self.kind, Some(&self.name)).map(|d| d.level)
    }

    pub fn peak(&self) -> f32 {
        if lookup(self.kind, Some(&self.name)).is_some_and(|d| d.running) { 1.0 } else { 0.0 }
    }

    fn pactl(&self, verb: &str, value: String) {
        let target = if self.kind == Kind::Headphones { "sink" } else { "source" };
        let _ = Command::new("pactl")
            .args([&format!("set-{target}-{verb}"), &self.name, &value])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        invalidate();
    }

    pub fn set_volume(&self, v: f32) {
        self.pactl("volume", format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round() as u32));
    }

    pub fn set_mute(&self, m: bool) {
        self.pactl("mute", if m { "1" } else { "0" }.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_amixer() {
        let text = "Simple mixer control 'Mic',0\n  Capabilities: cvolume\n  Mono: Capture 67 [100%] [0.00dB]\n\
                    Simple mixer control 'G435 Wireless Gaming Headset Playback Volum',0\n  Capabilities: volume\n  \
                    Limits: 0 - 175\n  Mono: 147 [84%] [-10.50dB]\n";
        assert_eq!(parse_amixer(text), Some(("G435 Wireless Gaming Headset Playback Volum".into(), -10.5)));
    }

    #[test]
    fn parses_pactl_json() {
        let sinks = r#"[
          {"name":"alsa_output.pci.hdmi","description":"HDMI","state":"SUSPENDED","mute":false,
           "volume":{"front-left":{"value_percent":"42%"}},"properties":{}},
          {"name":"alsa_output.usb-Logitech_G435_Wireless_Gaming_Headset-00.analog-stereo",
           "description":"G435 Wireless Gaming Headset Analog Stereo","state":"RUNNING","mute":true,
           "volume":{"front-left":{"value_percent":"60%"},"front-right":{"value_percent":"40%"}},
           "properties":{}}]"#;
        let d = parse(sinks, false);
        assert_eq!(d.len(), 1);
        assert!((d[0].level.volume - 0.5).abs() < 1e-6);
        assert!(d[0].level.muted && d[0].running);

        let sources = r#"[
          {"name":"alsa_output.usb-Logitech_G435.monitor","monitor_of_sink":"alsa_output.usb-Logitech_G435",
           "state":"IDLE","mute":false,"volume":{"mono":{"value_percent":"100%"}},"properties":{}},
          {"name":"alsa_input.usb-Logitech_G435.mono-fallback","monitor_of_sink":"n/a",
           "state":"IDLE","mute":false,"volume":{"mono":{"value_percent":"80%"}},"properties":{}}]"#;
        let d = parse(sources, true);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].name, "alsa_input.usb-Logitech_G435.mono-fallback");
    }
}
