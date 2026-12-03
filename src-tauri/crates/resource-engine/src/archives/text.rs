//! Historical TextAsset envelope, as documented by Ark-Unpacker (BSD-3-Clause).
//! https://github.com/isHarryh/Ark-Unpacker/blob/v5.x/src/DecodeTextAsset.py
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::io::Cursor;

// Protocol mask for the historical AES text format, not a resource-version gate.
const TEXT_MASK: &[u8; 32] = b"UITpAi82pHAWwnzqHRMCwPonJLIB3WCl";

pub fn document(raw: &[u8]) -> Result<Value> {
    if let Ok(value) = serde_json::from_slice::<Value>(raw) {
        return Ok(value);
    }
    ensure!(
        (160..=64 * 1024 * 1024).contains(&raw.len()) && (raw.len() - 144).is_multiple_of(16),
        "Invalid historical text envelope"
    );
    let key: [u8; 16] = TEXT_MASK[..16].try_into()?;
    let mut iv = [0u8; 16];
    for (i, value) in iv.iter_mut().enumerate() {
        *value = raw[128 + i] ^ TEXT_MASK[16 + i];
    }
    let decoded = cbc::Decryptor::<aes::Aes128>::new(&key.into(), &iv.into())
        .decrypt_padded_vec_mut::<Pkcs7>(&raw[144..])
        .map_err(|_| anyhow::anyhow!("Historical text padding is invalid"))?;
    if let Ok(value) = serde_json::from_slice::<Value>(&decoded) {
        return Ok(value);
    }
    let mut reader = Cursor::new(&decoded);
    let document = bson::Document::from_reader(&mut reader)
        .context("Historical text is neither JSON nor BSON")?;
    ensure!(
        reader.position() == decoded.len() as u64,
        "Historical text contains trailing data"
    );
    Ok(serde_json::to_value(document)?)
}
