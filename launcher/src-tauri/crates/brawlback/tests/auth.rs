//! auth.test.ts. Its describes "Brawlback's server address and accounts" (server_api.ts) and
//! "WebSocket frames" (ws_client.ts); "Brawlback's sign-in" (auth.ts) and "the connection
//! check's numbers" (peer_ping.ts) come with those files.

use ppo_brawlback::server_api::{account_from, http_base};
use ppo_brawlback::types::BrawlbackAccount;
use ppo_brawlback::ws_client::{decode_frames, encode_frame, MAX_MESSAGE_BYTES};
use ppo_settings::js_json;

#[test]
fn is_reached_over_tls_plain_only_on_this_computer() {
    assert_eq!(http_base("wss://15.204.91.26").unwrap(), "https://15.204.91.26");
    assert_eq!(http_base("wss://15.204.91.26/path?x=1").unwrap(), "https://15.204.91.26");
    assert_eq!(http_base("ws://127.0.0.1:18590").unwrap(), "http://127.0.0.1:18590");
    assert!(http_base("ws://example.com").is_err());
}

#[test]
fn reads_an_account_as_the_server_sends_it() {
    let json = |text: &str| js_json::parse(text).unwrap();
    assert_eq!(
        account_from(&json(r#"{"id":"u1","username":"sara","display_name":"Sara","avatar_url":"https://gravatar.com/a.png"}"#)).unwrap(),
        BrawlbackAccount { id: "u1".into(), username: "sara".into(), display_name: "Sara".into(), avatar_url: Some("https://gravatar.com/a.png".into()) }
    );
    assert_eq!(
        account_from(&json(r#"{"id":"u1","username":"sara","avatar_url":"https://example.com/track.png"}"#)).unwrap(),
        BrawlbackAccount { id: "u1".into(), username: "sara".into(), display_name: "sara".into(), avatar_url: None }
    );
    assert!(account_from(&json(r#"{"username":"sara"}"#)).is_err());
}

#[test]
fn come_back_as_they_were_sent_masked_or_not_short_or_long_also_in_pieces() {
    for length in [0usize, 5, 125, 126, 70_000] {
        let payload = vec![0x61u8; length];
        for mask in [true, false] {
            let frame = encode_frame(0x1, &payload, mask);
            let mut doubled = frame.clone();
            doubled.push(frame[0]);
            let (frames, rest) = decode_frames(&doubled, MAX_MESSAGE_BYTES).unwrap();
            assert_eq!(frames.len(), 1);
            assert!(frames[0].fin);
            assert_eq!(frames[0].opcode, 1);
            assert_eq!(frames[0].payload, payload);
            assert_eq!(rest, 1);
            assert_eq!(decode_frames(&frame[..frame.len() - 1], MAX_MESSAGE_BYTES).unwrap().0.len(), 0);
        }
    }
}

#[test]
fn refuses_a_frame_that_claims_to_be_huge() {
    let mut header = vec![0u8; 10];
    header[0] = 0x81;
    header[1] = 127;
    header[2..10].copy_from_slice(&(1u64 << 40).to_be_bytes());
    assert!(decode_frames(&header, MAX_MESSAGE_BYTES).is_err());
}
