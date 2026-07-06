//! ExtGState `/SMask`（ソフトマスク）統合テスト。
//!
//! ExtGState の `/SMask`（Luminosity / Alpha グループマスク）付きの
//! ドキュメントを生成して `render_page` し、マスクの通過・遮断を
//! ピクセルで確認する。さらに `to_bytes`→`from_bytes` 往復で同一
//! ピクセルが得られることを検証する（`mask_integration.rs` と同じ形）。

use pdf_rust::object::{Dictionary, Object, Stream};
use pdf_rust::Document;

/// SMask 用の透明グループ Form（BBox は 100x100 ページ全面）を作る。
fn group_form(content: &[u8]) -> Stream {
    let mut d = Dictionary::new();
    d.set("Type", Object::name("XObject"));
    d.set("Subtype", Object::name("Form"));
    d.set(
        "BBox",
        Object::Array(vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(100.0),
            Object::Real(100.0),
        ]),
    );
    let mut group = Dictionary::new();
    group.set("S", Object::name("Transparency"));
    d.set("Group", Object::Dictionary(group));
    Stream::new(d, content.to_vec())
}

/// 100x100 のページを作り、`smask` 辞書を `/GS0` の ExtGState に登録して、
/// 「/GS0 gs + 全面赤塗り」のコンテントを載せる。
fn build_doc_with_smask(smask: Dictionary) -> Document {
    let mut doc = Document::new();
    doc.add_page(100.0, 100.0).unwrap();

    let mut gs0 = Dictionary::new();
    gs0.set("Type", Object::name("ExtGState"));
    gs0.set("SMask", Object::Dictionary(smask));
    let mut ext = Dictionary::new();
    ext.set("GS0", Object::Dictionary(gs0));

    let page_id = doc.page_id(0).unwrap();
    let mut resources = doc.page_resources(page_id);
    resources.set("ExtGState", Object::Dictionary(ext));
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Resources", resources);

    doc.append_content_bytes(0, b"/GS0 gs 1 0 0 rg 0 0 100 100 re f".to_vec())
        .unwrap();
    doc
}

/// Luminosity マスク: 左半分だけ白いグループ → 左は赤が通り、右は
/// /BC 黒（既定）で遮られて下地の白が残る。保存→再読込でも同一ピクセル。
#[test]
fn smask_luminosity_renders_and_roundtrips() {
    // グループ: 左半分 (0,0)-(50,100) を白で塗る。
    let g = group_form(b"1 1 1 rg 0 0 50 100 re f");
    let mut smask = Dictionary::new();
    smask.set("Type", Object::name("Mask"));
    smask.set("S", Object::name("Luminosity"));
    smask.set("G", Object::Stream(g));

    let mut doc = build_doc_with_smask(smask);

    let pm = doc.render_page(0, 1.0).unwrap();
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();

    // 左（マスク白）は赤、右（マスク黒）は下地の白。
    let left = pm.pixel(25, 50).unwrap();
    let right = pm.pixel(75, 50).unwrap();
    assert!(left[0] > 200 && left[1] < 60, "左は赤: {:?}", left);
    assert!(
        right[0] > 200 && right[1] > 200 && right[2] > 200,
        "右は下地の白（遮断）: {:?}",
        right
    );

    // 往復一致。
    assert_eq!(pm.pixel(25, 50), pm2.pixel(25, 50));
    assert_eq!(pm.pixel(75, 50), pm2.pixel(75, 50));
}

/// Alpha マスク: 左半分だけ不透明（色は黒）のグループ → 左は通り、
/// 右（α=0）は遮られる。保存→再読込でも同一ピクセル。
#[test]
fn smask_alpha_renders_and_roundtrips() {
    // グループ: 左半分を黒で塗る（Alpha マスクは不透明度だけを見る）。
    let g = group_form(b"0 0 0 rg 0 0 50 100 re f");
    let mut smask = Dictionary::new();
    smask.set("Type", Object::name("Mask"));
    smask.set("S", Object::name("Alpha"));
    smask.set("G", Object::Stream(g));

    let mut doc = build_doc_with_smask(smask);

    let pm = doc.render_page(0, 1.0).unwrap();
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();

    let left = pm.pixel(25, 50).unwrap();
    let right = pm.pixel(75, 50).unwrap();
    assert!(left[0] > 200 && left[1] < 60, "左は赤（α=1）: {:?}", left);
    assert!(
        right[0] > 200 && right[1] > 200 && right[2] > 200,
        "右は下地の白（α=0）: {:?}",
        right
    );

    assert_eq!(pm.pixel(25, 50), pm2.pixel(25, 50));
    assert_eq!(pm.pixel(75, 50), pm2.pixel(75, 50));
}

/// /SMask /None による解除: 一度マスクを設定した後に /None の ExtGState を
/// 適用すると全面塗りに戻る。
#[test]
fn smask_none_release_renders_full() {
    let mut doc = Document::new();
    doc.add_page(100.0, 100.0).unwrap();

    // GS0 = Luminosity マスク（左半分白）、GS1 = /SMask /None。
    let g = group_form(b"1 1 1 rg 0 0 50 100 re f");
    let mut smask = Dictionary::new();
    smask.set("S", Object::name("Luminosity"));
    smask.set("G", Object::Stream(g));
    let mut gs0 = Dictionary::new();
    gs0.set("SMask", Object::Dictionary(smask));
    let mut gs1 = Dictionary::new();
    gs1.set("SMask", Object::name("None"));
    let mut ext = Dictionary::new();
    ext.set("GS0", Object::Dictionary(gs0));
    ext.set("GS1", Object::Dictionary(gs1));

    let page_id = doc.page_id(0).unwrap();
    let mut resources = doc.page_resources(page_id);
    resources.set("ExtGState", Object::Dictionary(ext));
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Resources", resources);

    doc.append_content_bytes(0, b"/GS0 gs /GS1 gs 1 0 0 rg 0 0 100 100 re f".to_vec())
        .unwrap();

    let pm = doc.render_page(0, 1.0).unwrap();
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();

    // マスク解除済みなので全面赤。
    let left = pm.pixel(25, 50).unwrap();
    let right = pm.pixel(75, 50).unwrap();
    assert!(left[0] > 200 && left[1] < 60, "左は赤: {:?}", left);
    assert!(right[0] > 200 && right[1] < 60, "右も赤: {:?}", right);

    assert_eq!(pm.pixel(25, 50), pm2.pixel(25, 50));
    assert_eq!(pm.pixel(75, 50), pm2.pixel(75, 50));
}

/// 不正な /SMask（/G 欠落）は無視され、全面が不透明で塗られる。
#[test]
fn smask_invalid_dict_is_ignored() {
    let mut smask = Dictionary::new();
    smask.set("S", Object::name("Luminosity"));
    // /G が無い → 無効。
    let doc = build_doc_with_smask(smask);

    let pm = doc.render_page(0, 1.0).unwrap();
    let left = pm.pixel(25, 50).unwrap();
    let right = pm.pixel(75, 50).unwrap();
    assert!(left[0] > 200 && left[1] < 60, "左は赤: {:?}", left);
    assert!(right[0] > 200 && right[1] < 60, "右も赤: {:?}", right);
}
