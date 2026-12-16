//! What the hand-over window shows while a Brawlback match takes the player from our game to
//! Brawlback's Dolphin (transition_window.rs): the sidebar's Brawlback match box on its own, the
//! same three lines in the same words (renderer/app/shell/queue_box.tsx BrawlbackMatchBox; a test
//! there holds the two to each other). A plain page with nothing to load, so it is on the screen at
//! once. (launcher/src/dolphin/brawlback/transition_page.ts has the same words, for the page's tests.)

use crate::types::{MatchPhase, BRAWLBACK_NAME};

/// The launcher's default Theme Color (renderer/styles/theme_color.ts).
pub const TRANSITION_DEFAULT_COLOR: &str = "#5463c8";

/// `TRANSITION_SIZE`.
pub const TRANSITION_SIZE: (u32, u32) = (340, 92);

/// As the sidebar's box says them (SpectateMessages.vs / and, ModsMessages.opening, SocialMessages.connecting).
pub mod transition_words {
    pub const VS: &str = "vs";
    pub const AND: &str = "&";
    pub const OPENING: &str = "Starting Dolphin\u{2026}";
    pub const CONNECTING: &str = "Connecting...";
}

/// The line under the opponents: what the match waits on.
pub fn transition_phase_text(phase: MatchPhase) -> &'static str {
    if matches!(phase, MatchPhase::Connecting | MatchPhase::Synchronizing) {
        transition_words::CONNECTING
    } else {
        transition_words::OPENING
    }
}

pub fn transition_opponents(opponents: &[String]) -> String {
    if opponents.is_empty() {
        String::new()
    } else {
        format!("{} {}", transition_words::VS, opponents.join(&format!(" {} ", transition_words::AND)))
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn color_of(value: Option<&str>) -> &str {
    match value {
        Some(v) if v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) => v,
        _ => TRANSITION_DEFAULT_COLOR,
    }
}

/// The page: Brawlback's mark in a turning ring, its name, the opponents, the phase.
pub fn transition_html(opponents: &[String], phase: MatchPhase, theme_color: Option<&str>) -> String {
    let color = color_of(theme_color);
    let name = escape_html(BRAWLBACK_NAME);
    let opponents = escape_html(&transition_opponents(opponents));
    let phase = escape_html(transition_phase_text(phase));
    format!(
        r##"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<style>
  html, body {{ margin: 0; height: 100%; overflow: hidden; background: #171a2e; }}
  body {{
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 20px;
    border: 2px solid {color};
    color: #e9e9e9;
    font: 600 14px/1.35 "Segoe UI", system-ui, sans-serif;
    user-select: none;
    cursor: default;
  }}
  .mark {{ position: relative; flex: none; width: 48px; height: 48px; display: grid; place-items: center; }}
  .mark svg {{ width: 25px; height: 24px; fill: currentColor; }}
  .ring {{
    position: absolute;
    inset: 0;
    border: 3px solid rgb(255 255 255 / 14%);
    border-top-color: {color};
    border-radius: 50%;
    animation: turn 0.9s linear infinite;
  }}
  @keyframes turn {{ to {{ transform: rotate(360deg); }} }}
  .text {{ min-width: 0; }}
  .name {{ font-size: 16px; font-weight: 700; }}
  .sub {{ color: #b4b4b4; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
</style>
</head>
<body>
  <div class="mark">
    <div class="ring"></div>
    <svg viewBox="0 0 662.04 624.51" role="img" aria-label="{name}">
      <path d="M205.68,269.48l101.79,58.77v117.54l-101.79,58.77-101.79-58.77v-117.54l101.79-58.77M205.68,149.51L0,268.26v237.5l205.68,118.75,205.68-118.75v-237.5l-205.68-118.75h0Z"/>
      <polygon points="540.07 191.66 540.07 191.64 540.05 191.65 333.68 72.5 332.79 192.19 436.07 251.82 436.07 370.72 540.07 429.73 540.07 191.66 540.07 191.66 540.07 191.66"/>
      <polygon points="662.04 119.16 662.04 119.14 662.02 119.15 455.65 0 454.76 119.69 558.04 179.32 558.04 298.22 662.04 357.23 662.04 119.16 662.04 119.16 662.04 119.16"/>
    </svg>
  </div>
  <div class="text">
    <div class="name">{name}</div>
    <div class="sub">{opponents}</div>
    <div class="sub" id="phase">{phase}</div>
  </div>
</body>
</html>"##
    )
}
