use serde_json::Value;
use std::{
    env, fs,
    io::{BufRead, BufReader},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::Command,
    thread,
    time::Duration,
};

const OUTPUT: &str = "VIRTUAL1080";
const CONNECTOR: &str = "HDMI-A-1";
const DESCRIPTION: &str = "Acer Technologies Acer G185HV";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn hypr(args: &[&str]) -> Result<String> {
    let output = Command::new("hyprctl").args(args).output()?;
    let text = String::from_utf8(output.stdout)?;
    if !output.status.success() || text.starts_with("error:") {
        return Err(format!(
            "hyprctl {args:?}: {text} {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(text)
}

fn eval(code: &str) -> Result<()> {
    hypr(&["eval", code])?;
    Ok(())
}

fn monitors() -> Result<Vec<Value>> {
    Ok(serde_json::from_str(&hypr(&["monitors", "all", "-j"])?)?)
}

fn target(monitors: &[Value]) -> Option<&Value> {
    monitors.iter().find(|m| {
        m["name"] == CONNECTOR
            && m["description"]
                .as_str()
                .is_some_and(|d| d == DESCRIPTION || d.starts_with(&format!("{DESCRIPTION} ")))
    })
}

fn virtual_output(monitors: &[Value]) -> Option<&Value> {
    monitors.iter().find(|m| m["name"] == OUTPUT)
}

fn layout_is_disjoint(monitors: &[Value]) -> bool {
    let rectangles: Vec<_> = monitors
        .iter()
        .filter(|m| m["mirrorOf"] == "none" && m["disabled"] != true)
        .map(|m| {
            let scale = m["scale"].as_f64().unwrap_or(1.0);
            (
                m["x"].as_f64().unwrap_or(0.0),
                m["y"].as_f64().unwrap_or(0.0),
                m["width"].as_f64().unwrap_or(0.0) / scale,
                m["height"].as_f64().unwrap_or(0.0) / scale,
            )
        })
        .collect();
    for (index, &(x, y, w, h)) in rectangles.iter().enumerate() {
        for &(xx, yy, ww, hh) in &rectangles[index + 1..] {
            if x < xx + ww && xx < x + w && y < yy + hh && yy < y + h {
                return false;
            }
        }
    }
    true
}

fn ready(monitors: &[Value]) -> bool {
    let (Some(physical), Some(source)) = (target(monitors), virtual_output(monitors)) else {
        return false;
    };
    source["hardwareDetails"]["backend"] == "headless"
        && layout_is_disjoint(monitors)
        && source["width"] == 1920
        && source["height"] == 1080
        && source["scale"].as_f64() == Some(1.0)
        && physical["width"] == 1366
        && physical["height"] == 768
        && source["id"].as_u64().is_some_and(|id| {
            physical["mirrorOf"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                == Some(id)
        })
        && monitors
            .iter()
            .filter(|m| m["name"] == "eDP-1")
            .all(|m| m["mirrorOf"] == "none")
}

fn marker() -> Result<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or(PathBuf::from(env::var("HOME")?).join(".local/state"));
    Ok(state.join("monitor-1080/enabled"))
}

fn runtime() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var("XDG_RUNTIME_DIR")?))
}

// JSON quoting also safely quotes connector/workspace strings for Lua here.
fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap()
}

fn move_workspaces(before: &[Value], from: &str, to: &str) -> Result<()> {
    let current: Vec<Value> = serde_json::from_str(&hypr(&["workspaces", "-j"])?)?;
    for workspace in before.iter().filter(|w| w["monitor"] == from) {
        let Some(name) = workspace["name"].as_str() else {
            continue;
        };
        if current.iter().any(|w| w["name"] == name) {
            eval(&format!(
                "hl.dispatch(hl.dsp.workspace.move({{ workspace = {}, monitor = {} }}))",
                quote(name),
                quote(to)
            ))?;
        }
    }
    Ok(())
}

fn apply(before: &[Value]) -> Result<()> {
    if ready(before) {
        return Ok(());
    }
    if let Some(existing) = virtual_output(before)
        && existing["hardwareDetails"]["backend"] != "headless"
    {
        return Err("VIRTUAL1080 already exists and is not a headless output".into());
    }
    let workspaces: Vec<Value> = serde_json::from_str(&hypr(&["workspaces", "-j"])?)?;
    let focused: Value = serde_json::from_str(&hypr(&["activewindow", "-j"])?)?;
    let physical = target(before).ok_or("Acer is not connected")?;
    let special = physical["specialWorkspace"]["name"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let had_focus = physical["focused"] == true;
    let left = before
        .iter()
        .find(|m| m["name"] == "eDP-1")
        .is_some_and(|laptop| {
            physical["x"].as_i64().unwrap_or(0) < laptop["x"].as_i64().unwrap_or(0)
        });
    let (vx, lx) = if left { (0, 1920) } else { (1920, 0) };
    if virtual_output(before).is_none() {
        // Create outside the current desktop: HDMI is still an independent output
        // at this point, so creating the virtual screen at its final x would overlap.
        let staging_x = before
            .iter()
            .map(|m| {
                m["x"].as_f64().unwrap_or(0.0)
                    + m["width"].as_f64().unwrap_or(0.0) / m["scale"].as_f64().unwrap_or(1.0)
            })
            .fold(0.0_f64, f64::max)
            .ceil() as i64;
        eval(&format!(
            "hl.monitor({{ output = \"{OUTPUT}\", mode = \"1920x1080@60\", position = \"{staging_x}x0\", scale = 1 }})"
        ))?;
        hypr(&["output", "create", "headless", OUTPUT])?;
    }
    eval(&format!(
        "hl.monitor({{ output = \"{CONNECTOR}\", mode = \"1366x768@59.79\", position = \"auto\", scale = 1, mirror = \"{OUTPUT}\" }}); hl.monitor({{ output = \"eDP-1\", mode = \"preferred\", position = \"{lx}x0\", scale = 1, mirror = \"\" }}); hl.monitor({{ output = \"{OUTPUT}\", mode = \"1920x1080@60\", position = \"{vx}x0\", scale = 1 }})"
    ))?;
    move_workspaces(&workspaces, CONNECTOR, OUTPUT)?;
    if had_focus {
        eval(&format!(
            "hl.dispatch(hl.dsp.focus({{ monitor = \"{OUTPUT}\" }}))"
        ))?;
        if let Some(name) = special.strip_prefix("special:") {
            // Moving a special workspace may already show it. Toggle only if hidden.
            let now = monitors()?;
            if virtual_output(&now).is_some_and(|m| m["specialWorkspace"]["name"] != special) {
                eval(&format!(
                    "hl.dispatch(hl.dsp.workspace.toggle_special({}))",
                    quote(name)
                ))?;
            }
        }
        if let Some(address) = focused["address"].as_str() {
            eval(&format!(
                "hl.dispatch(hl.dsp.focus({{ window = {} }}))",
                quote(&format!("address:{address}"))
            ))?;
        }
    }
    if !ready(&monitors()?) {
        return Err("1080p virtual mirror verification failed".into());
    }
    println!("Enabled: 1920x1080@60 -> GPU mirror -> Acer 1366x768@59.79");
    Ok(())
}

fn restore(before: &[Value]) -> Result<()> {
    let Some(source) = virtual_output(before) else {
        // Recover an orphaned mirror if a source was removed outside this tool.
        if target(before).is_some_and(|m| m["mirrorOf"] != "none") {
            eval(&format!(
                "hl.monitor({{ output = \"{CONNECTOR}\", mirror = \"\" }})"
            ))?;
            hypr(&["reload"])?;
        }
        return Ok(());
    };
    if source["hardwareDetails"]["backend"] != "headless" {
        return Err("Refusing to remove a non-headless output".into());
    }
    let workspaces: Vec<Value> = serde_json::from_str(&hypr(&["workspaces", "-j"])?)?;
    // Move the virtual source away before returning HDMI to the native layout.
    let staging_x = before
        .iter()
        .map(|m| {
            m["x"].as_f64().unwrap_or(0.0)
                + m["width"].as_f64().unwrap_or(0.0) / m["scale"].as_f64().unwrap_or(1.0)
        })
        .fold(0.0_f64, f64::max)
        .ceil() as i64;
    eval(&format!(
        "hl.monitor({{ output = \"{OUTPUT}\", position = \"{staging_x}x0\" }})"
    ))?;
    // Detach the mirror BEFORE removing its source (Hyprland teardown requirement).
    eval(&format!(
        "hl.monitor({{ output = \"{CONNECTOR}\", mirror = \"\" }})"
    ))?;
    hypr(&["reload"])?;
    let destination = if target(before).is_some() {
        CONNECTOR
    } else {
        "eDP-1"
    };
    move_workspaces(&workspaces, OUTPUT, destination)?;
    hypr(&["output", "remove", OUTPUT])?;
    hypr(&["reload"])?;
    if virtual_output(&monitors()?).is_some() {
        return Err("Virtual output still exists after restoration".into());
    }
    println!("Restored native monitor configuration");
    Ok(())
}

fn reconcile() -> Result<()> {
    let lock = fs::File::create(runtime()?.join("monitor-1080-operation.lock"))?;
    lock.lock()?;
    let before = monitors()?;
    if marker()?.exists() && target(&before).is_some() {
        if let Err(error) = apply(&before) {
            let _ = fs::remove_file(marker()?);
            if let Ok(now) = monitors() {
                let _ = restore(&now);
            }
            return Err(error);
        }
    } else if virtual_output(&before).is_some() {
        restore(&before)?;
    }
    Ok(())
}

fn watch() -> Result<()> {
    let lock = fs::File::create(runtime()?.join("monitor-1080-watch.lock"))?;
    lock.try_lock()?;
    let socket = runtime()?
        .join("hypr")
        .join(env::var("HYPRLAND_INSTANCE_SIGNATURE")?)
        .join(".socket2.sock");
    let stream = UnixStream::connect(socket)?;
    reconcile()?;
    for line in BufReader::new(stream).lines() {
        let line = line?;
        let event = line.split(">>").next().unwrap_or("");
        if matches!(event, "monitoradded" | "monitorremoved" | "configreloaded") {
            // Let compositor teardown and Omarchy workspace hooks finish first.
            thread::sleep(Duration::from_millis(200));
            reconcile()?;
        }
    }
    Ok(())
}

fn run() -> Result<()> {
    match env::args().nth(1).as_deref().unwrap_or("status") {
        "on" => {
            let path = marker()?;
            let mirror_toggle = path
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("omarchy/toggles/hypr/internal-monitor-mirror.lua");
            if mirror_toggle.exists() {
                return Err("Disable Omarchy's laptop-mirror toggle first: omarchy hyprland monitor internal mirror off".into());
            }
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, "enabled\n")?;
            reconcile()?;
            status()?;
        }
        "off" => {
            let path = marker()?;
            if path.exists() {
                fs::remove_file(path)?;
            }
            reconcile()?;
        }
        "watch" => watch()?,
        "status" => status()?,
        _ => return Err("Usage: monitor-1080 [on|off|status|watch]".into()),
    }
    Ok(())
}

fn status() -> Result<()> {
    let all = monitors()?;
    for monitor in all
        .iter()
        .filter(|m| m["name"] == OUTPUT || m["name"] == CONNECTOR || m["name"] == "eDP-1")
    {
        println!(
            "{}: {}x{} @ {} Hz | scale {} | backend {} | mirrorOf {}",
            monitor["name"],
            monitor["width"],
            monitor["height"],
            monitor["refreshRate"],
            monitor["scale"],
            monitor["hardwareDetails"]["backend"],
            monitor["mirrorOf"]
        );
    }
    if ready(&all) {
        println!("VERIFIED: independent 1920x1080 desktop mirrored onto the Acer.");
        Ok(())
    } else {
        Err("Virtual 1080p is not active".into())
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("monitor-1080: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Vec<Value> {
        vec![
            json!({"name": CONNECTOR, "description": DESCRIPTION, "width":1366,"height":768,"mirrorOf":"7","dpmsStatus":true}),
            json!({"name": OUTPUT,"id":7,"width":1920,"height":1080,"scale":1.0,"dpmsStatus":true,"hardwareDetails":{"backend":"headless"}}),
        ]
    }

    #[test]
    fn requires_actual_mirror_connection() {
        let mut monitors = fixture();
        assert!(ready(&monitors));
        monitors[0]["mirrorOf"] = json!("none");
        assert!(!ready(&monitors));
    }

    #[test]
    fn ignores_other_monitors_and_disconnection() {
        let mut monitors = fixture();
        monitors[0]["description"] = json!("Different monitor");
        assert!(target(&monitors).is_none());
        assert!(!ready(&monitors));
        assert!(!ready(&[]));
    }

    #[test]
    fn requires_full_hd_logical_area_and_safe_physical_mode() {
        for (index, key, value) in [
            (1, "width", json!(1366)),
            (1, "scale", json!(1.5)),
            (0, "width", json!(1920)),
        ] {
            let mut monitors = fixture();
            monitors[index][key] = value;
            assert!(!ready(&monitors));
        }
    }

    #[test]
    fn sleeping_displays_do_not_disable_the_feature() {
        let mut monitors = fixture();
        monitors[0]["dpmsStatus"] = json!(false);
        monitors[1]["dpmsStatus"] = json!(false);
        assert!(ready(&monitors));
    }

    #[test]
    fn laptop_must_remain_independent() {
        let mut monitors = fixture();
        monitors.push(json!({"name":"eDP-1", "mirrorOf":"7"}));
        assert!(!ready(&monitors));
        monitors[2]["mirrorOf"] = json!("none");
        assert!(ready(&monitors));
    }

    #[test]
    fn rejects_overlapping_desktops_but_allows_mirrored_coordinates() {
        let mut monitors = fixture();
        monitors[1]["mirrorOf"] = json!("none");
        monitors.push(json!({"name":"eDP-1", "mirrorOf":"none", "width":1920, "height":1080, "x":1366, "y":0, "scale":1.0}));
        assert!(!ready(&monitors));
        monitors[2]["x"] = json!(1920);
        assert!(ready(&monitors));
    }
}
