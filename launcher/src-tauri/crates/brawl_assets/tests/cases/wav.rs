//! WAV writing and reading.

use ppo_brawl_assets::js::{latin1_slice, read_i16le, read_u16le, read_u32le};
use ppo_brawl_assets::wav::{decode_wav, encode_wav};

#[test]
fn writes_a_44_byte_riff_pcm16_header_and_interleaved_little_endian_samples() {
    let wav = encode_wav(22050.0, &[vec![1, -2, 32767], vec![-32768, 5]]).unwrap();
    assert_eq!(wav.len(), 44 + 3 * 2 * 2);
    assert_eq!(latin1_slice(&wav, 0, 4), "RIFF");
    assert_eq!(read_u32le(&wav, 4).unwrap() as usize, wav.len() - 8);
    assert_eq!(latin1_slice(&wav, 8, 16), "WAVEfmt ");
    assert_eq!(read_u32le(&wav, 16).unwrap(), 16);
    assert_eq!(read_u16le(&wav, 20).unwrap(), 1); // PCM
    assert_eq!(read_u16le(&wav, 22).unwrap(), 2); // channels
    assert_eq!(read_u32le(&wav, 24).unwrap(), 22050);
    assert_eq!(read_u32le(&wav, 28).unwrap(), 22050 * 4); // byte rate
    assert_eq!(read_u16le(&wav, 32).unwrap(), 4); // block align
    assert_eq!(read_u16le(&wav, 34).unwrap(), 16);
    assert_eq!(latin1_slice(&wav, 36, 40), "data");
    assert_eq!(read_u32le(&wav, 40).unwrap(), 12);
    let samples: Vec<i16> = (0..6).map(|i| read_i16le(&wav, 44 + i * 2).unwrap()).collect();
    assert_eq!(samples, [1, -32768, -2, 5, 32767, 0]);

    let back = decode_wav(&wav).unwrap();
    assert_eq!(back.sample_rate, 22050);
    assert_eq!(back.channels, [vec![1, -2, 32767], vec![-32768, 5, 0]]);
}

#[test]
fn refuses_an_empty_channel_list_and_non_wav_input() {
    assert!(encode_wav(8000.0, &[]).is_err());
    let err = decode_wav(b"RIFX0000WAVE").unwrap_err();
    assert!(err.message.contains("not a RIFF"), "{}", err.message);
}
