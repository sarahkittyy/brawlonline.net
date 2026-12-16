//! A stand-in for the launcher's installer (and for elevate.exe) in the update engine's tests: it
//! installs nothing. It appends one JSON line to the file named by `PPO_STAND_IN_OUT` with how it
//! was started: its own path, its arguments, its working folder and its environment. Without that
//! variable it does nothing.

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn main() {
    let Some(out) = std::env::var_os("PPO_STAND_IN_OUT") else { return };
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| json_string(&a.to_string_lossy())).collect();
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut env: Vec<(String, String)> =
        std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    env.sort();
    let env: Vec<String> = env.iter().map(|(k, v)| format!("{}:{}", json_string(k), json_string(v))).collect();
    let line = format!(
        "{{\"exe\":{},\"args\":[{}],\"cwd\":{},\"env\":{{{}}}}}\n",
        json_string(&exe),
        args.join(","),
        json_string(&cwd),
        env.join(",")
    );
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(out) {
        let _ = file.write_all(line.as_bytes());
    }
}
