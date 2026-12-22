//! 与网页登录接口互通的公钥封装、请求体和响应体编解码。

use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit, block_padding::Pkcs7};
use anyhow::Context;
use base64::{Engine, engine::general_purpose::STANDARD};
use rsa::{Pkcs1v15Encrypt, RsaPublicKey, pkcs8::DecodePublicKey};
use serde_json::Value;
use sha1::{Digest, Sha1};

// 网页协议中固定的两层编码参数，与每次会话协商的密钥无关。
const BODY_KEY: &[u8; 32] = b"UqEZkrjCKfa02pP6jntzFmkzOz86zHUC";
const DATA_KEY: &[u8; 16] = b"qPqDw263XgFgL3u8";

pub(super) fn wrap_key(public_key: &str, secret: &str) -> anyhow::Result<String> {
    let key = if public_key.trim_start().starts_with("-----BEGIN") {
        RsaPublicKey::from_public_key_pem(public_key)?
    } else {
        RsaPublicKey::from_public_key_der(&STANDARD.decode(public_key.trim())?)?
    };
    let ciphertext = key.encrypt(&mut rand::thread_rng(), Pkcs1v15Encrypt, secret.as_bytes())?;
    Ok(STANDARD.encode(ciphertext))
}

pub(super) fn sec_info(password: &str) -> String {
    hex::encode_upper(
        Sha1::new()
            .chain_update(b"fetion.com.cn:")
            .chain_update(password)
            .finalize(),
    )
}

pub(super) fn encode(payload: &str) -> String {
    let iv: [u8; 16] = rand::random();
    let encrypted = cbc::Encryptor::<aes::Aes256>::new(BODY_KEY.into(), &iv.into())
        .encrypt_padded_vec_mut::<Pkcs7>(payload.as_bytes());
    STANDARD.encode([iv.as_slice(), &encrypted].concat())
}

pub(super) fn decrypt_body(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let raw = STANDARD.decode(bytes.trim_ascii())?;
    let (iv, ciphertext) = raw.split_at_checked(16).context("登录响应过短")?;
    cbc::Decryptor::<aes::Aes256>::new(BODY_KEY.into(), iv.into())
        .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
        .context("登录响应解码失败")
}

pub(super) fn decode(bytes: &[u8], login: bool) -> anyhow::Result<Value> {
    let mut response: Value = if bytes.trim_ascii_start().starts_with(b"{") {
        serde_json::from_slice(bytes)?
    } else {
        serde_json::from_slice(&decrypt_body(bytes)?)?
    };
    // 取公钥时 data 也可能是字符串，只有登录结果需要解第二层。
    if login && let Some(data) = response["data"].as_str().filter(|s| !s.is_empty()) {
        let plain = ecb::Decryptor::<aes::Aes128>::new(DATA_KEY.into())
            .decrypt_padded_vec_mut::<Pkcs7>(&hex::decode(data)?)
            .context("登录数据解码失败")?;
        response["data"] = serde_json::from_slice(&plain)?;
    }
    Ok(response)
}
