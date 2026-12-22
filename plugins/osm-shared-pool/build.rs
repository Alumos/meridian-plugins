use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=data/ptskm.jpg");
    let bytes = fs::read("data/ptskm.jpg").expect("read data/ptskm.jpg");
    let mut out = String::with_capacity(23 + bytes.len().div_ceil(3) * 4);
    out.push_str("data:image/jpeg;base64,");
    base64_encode_into(&bytes, &mut out);
    let dest = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("ptskm.dataurl");
    fs::write(dest, out).expect("write ptskm.dataurl");
}

fn base64_encode_into(bytes: &[u8], out: &mut String) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
}
