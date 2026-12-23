//! 暗号化 PDF（V1/V2/V4/V5）の読み込み統合テスト。
//!
//! フィクスチャは `tests/fixtures/encrypted_*.pdf`（PyMuPDF で生成。R5 と
//! `*_plainmeta.pdf` は OpenSSL で組み立てて MuPDF で検証したもの。
//! 再生成スクリプトは `tests/fixtures/gen_encrypted_pdfs.py`）。
//! ユーザーパスワード = 空（`*_userpw.pdf` は "user-secret"）、
//! オーナーパスワード = "owner-secret"。
//! 期待テキスト: "Hello, Encrypted PDF!"

use pdf_rust::{Document, PdfError};

const EXPECTED: &str = "Hello, Encrypted PDF!";
/// 生成スクリプトが直接組み立てたフィクスチャの `/Title`（文字列の復号確認用）。
const MANUAL_TITLE: &str = "Encrypted Title";

fn load_fixture(name: &str) -> Vec<u8> {
    let path = format!("tests/fixtures/{name}");
    std::fs::read(&path).unwrap_or_else(|_| panic!("missing fixture {path}"))
}

fn assert_decrypted(name: &str) {
    let bytes = load_fixture(name);
    let doc = Document::from_bytes(&bytes).unwrap_or_else(|e| panic!("failed to load {name}: {e}"));
    assert_eq!(doc.page_count(), 1, "{name}: page count");
    let text = doc
        .extract_text(0)
        .unwrap_or_else(|e| panic!("failed to extract text from {name}: {e}"));
    assert!(
        text.contains(EXPECTED),
        "{name}: expected text not found.\n  got: {text:?}"
    );
}

/// 平文版は対照として正しく読めるはず。
#[test]
fn plain_fixture_baseline() {
    assert_decrypted("encrypted_plain.pdf");
}

/// V1 / R2: RC4-40bit、空ユーザーパスワード。
#[test]
fn decrypts_rc4_40() {
    assert_decrypted("encrypted_rc4_40.pdf");
}

/// V2 / R3: RC4-128bit、空ユーザーパスワード。
#[test]
fn decrypts_rc4_128() {
    assert_decrypted("encrypted_rc4_128.pdf");
}

/// V4 / R4 AESV2: AES-128、空ユーザーパスワード。
#[test]
fn decrypts_aes_128() {
    assert_decrypted("encrypted_aes_128.pdf");
}

/// V5 / R6 AESV3: AES-256、空ユーザーパスワード（PDF 2.0）。
#[test]
fn decrypts_aes_256() {
    assert_decrypted("encrypted_aes_256.pdf");
}

/// V5 / R5 AESV3: AES-256、空ユーザーパスワード（Acrobat 9 の暫定方式）。
#[test]
fn decrypts_aes_256_r5() {
    assert_decrypted("encrypted_aes_256_r5.pdf");
}

/// R5 でユーザーパスワードが設定された PDF は、ユーザー・オーナーどちらの
/// パスワードでも開け、ストリームと文字列の両方が復号される。
/// このフィクスチャの /U・/O は 127 バイトまでゼロ埋めされている。
#[test]
fn r5_opens_with_user_or_owner_password() {
    let bytes = load_fixture("encrypted_aes_256_r5_userpw.pdf");
    for pw in ["user-secret", "owner-secret"] {
        let doc = Document::from_bytes_with_password(&bytes, pw.as_bytes())
            .unwrap_or_else(|e| panic!("{pw}: {e}"));
        assert!(doc.extract_text(0).unwrap().contains(EXPECTED), "{pw}");
        assert_eq!(doc.title().as_deref(), Some(MANUAL_TITLE), "{pw}");
    }
}

/// R5 でパスワードが無い・間違っている場合は明示的なエラーになる。
#[test]
fn r5_rejects_missing_or_wrong_password() {
    let bytes = load_fixture("encrypted_aes_256_r5_userpw.pdf");
    for pw in [&b""[..], b"wrong", b"user-secret "] {
        match Document::from_bytes_with_password(&bytes, pw) {
            Err(PdfError::Invalid(m)) => assert!(m.contains("password"), "{m}"),
            other => panic!("{pw:?}: unexpected result {:?}", other.map(|_| ())),
        }
    }
}

/// 暗号化されていないストリーム（`/EncryptMetadata false` の `/Type /Metadata` と
/// `/Crypt` の `/Identity` 指定）は復号せず、再保存しても内容が変わらない。
fn assert_plaintext_streams_survive(name: &str) {
    let xmp = format!("{:<64}", "<x:xmpmeta>Plain XMP Metadata</x:xmpmeta>");
    let mut doc = Document::from_bytes(&load_fixture(name)).unwrap();
    let saved = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&saved).unwrap();
    for (label, doc) in [("loaded", &doc), ("resaved", &reloaded)] {
        // 暗号化されている側（本文ストリームと文字列）は従来どおり復号される。
        assert!(doc.extract_text(0).unwrap().contains(EXPECTED), "{label}");
        assert_eq!(doc.title().as_deref(), Some(MANUAL_TITLE), "{label}");
        for num in [8, 9] {
            let stream = doc.get_object((num, 0)).unwrap().as_stream().unwrap();
            let data = doc.get_stream_data(stream).unwrap();
            let text = String::from_utf8_lossy(&data);
            assert_eq!(text, xmp, "{name} {label}: object {num}");
        }
    }
}

#[test]
fn plaintext_streams_survive_r4() {
    assert_plaintext_streams_survive("encrypted_aes_128_plainmeta.pdf");
}

#[test]
fn plaintext_streams_survive_r5() {
    assert_plaintext_streams_survive("encrypted_aes_256_r5_plainmeta.pdf");
}

#[test]
fn plaintext_streams_survive_r6() {
    assert_plaintext_streams_survive("encrypted_aes_256_plainmeta.pdf");
}

/// オーナーパスワードでも開けるはず（ユーザーパスワード認証経由）。
#[test]
fn opens_with_owner_password() {
    let bytes = load_fixture("encrypted_aes_128.pdf");
    let doc = Document::from_bytes_with_password(&bytes, b"owner-secret").expect("owner password");
    let text = doc.extract_text(0).unwrap();
    assert!(text.contains(EXPECTED));
}

/// 暗号化 PDF を読み込んで再保存すると平文として書き出される（/Encrypt が外れる）。
#[test]
fn saving_loaded_encrypted_pdf_outputs_plaintext() {
    let bytes = load_fixture("encrypted_aes_128.pdf");
    let mut doc = Document::from_bytes(&bytes).unwrap();
    let saved = doc.to_bytes().unwrap();
    // 出力には Encrypt キーが trailer に含まれない（実装は trailer から除去）。
    let trailer_idx = saved
        .windows(7)
        .rposition(|w| w == b"trailer")
        .expect("trailer keyword");
    let trailer = &saved[trailer_idx..];
    assert!(
        !trailer.windows(8).any(|w| w == b"/Encrypt"),
        "trailer still references /Encrypt"
    );
    // 平文化されたバイト列を再読込しても本文が取れる。
    let reloaded = Document::from_bytes(&saved).unwrap();
    assert!(reloaded.extract_text(0).unwrap().contains(EXPECTED));
}
