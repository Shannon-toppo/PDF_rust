//! JBIG2Decode 統合テスト。
//!
//! JBIG2 エンコーダを持たないため、`src/filters/jbig2/` のユニットテストと
//! 同じ最小ストリーム（ページ情報セグメントのみ）をハンドエンコードし、
//! フィルタチェーンと描画パイプラインを通しで検証する。

use pdf_rust::filters;
use pdf_rust::object::{Dictionary, Object, Stream};
use pdf_rust::Document;

/// ページ情報セグメントだけの最小 JBIG2 ストリーム（PDF 埋め込み形式）。
/// `default_pixel` が 1 なら全黒、0 なら全白のページになる。
fn build_min_stream(width: u32, height: u32, default_pixel: u8) -> Vec<u8> {
    let mut s = Vec::new();
    // ---- ページ情報セグメントヘッダ ----
    s.extend_from_slice(&1u32.to_be_bytes()); // 番号 1
    s.push(48); // type=48 PageInformation
    s.push(0); // 参照 0 件
    s.push(1); // page assoc = 1
    s.extend_from_slice(&19u32.to_be_bytes()); // data length

    // ---- ページ情報セグメントデータ ----
    s.extend_from_slice(&width.to_be_bytes());
    s.extend_from_slice(&height.to_be_bytes());
    s.extend_from_slice(&100u32.to_be_bytes()); // xres
    s.extend_from_slice(&100u32.to_be_bytes()); // yres
    s.push((default_pixel & 1) << 2); // flags
    s.extend_from_slice(&0u16.to_be_bytes()); // stripe info

    // ---- end-of-page セグメント ----
    s.extend_from_slice(&2u32.to_be_bytes());
    s.push(49); // type=49
    s.push(0);
    s.push(1);
    s.extend_from_slice(&0u32.to_be_bytes()); // length=0
    s
}

/// `decode_stream` 経由で JBIG2 が呼ばれることを確認（filters/mod.rs 配線テスト）。
#[test]
fn decode_stream_dispatches_to_jbig2() {
    let mut dict = Dictionary::new();
    dict.set("Filter", Object::name("JBIG2Decode"));

    // default_pixel=1（黒背景）→ PDF 規約へ反転後 0=黒 → 全 0x00
    let out = filters::decode_stream(&dict, &build_min_stream(16, 4, 1), None).unwrap();
    assert_eq!(out.len(), 2 * 4); // stride=2, h=4
    assert!(out.iter().all(|b| *b == 0x00));

    // default_pixel=0（白背景）→ 全 0xFF
    let out = filters::decode_stream(&dict, &build_min_stream(16, 4, 0), None).unwrap();
    assert!(out.iter().all(|b| *b == 0xFF));
}

/// JBIG2 画像 XObject が描画され、`to_bytes`→`from_bytes` 往復後も
/// 同じピクセルになる。
#[test]
fn jbig2_image_renders_and_roundtrips() {
    let mut doc = Document::new();
    doc.add_page(100.0, 100.0).unwrap();

    // 全黒 16x4 の JBIG2 ストリームを画像 XObject として追加する。
    let mut d = Dictionary::new();
    d.set("Type", Object::name("XObject"));
    d.set("Subtype", Object::name("Image"));
    d.set("Width", Object::Integer(16));
    d.set("Height", Object::Integer(4));
    d.set("BitsPerComponent", Object::Integer(1));
    d.set("ColorSpace", Object::name("DeviceGray"));
    let mut stream = Stream::new(d, build_min_stream(16, 4, 1));
    // Stream::new は Filter を削除するため、構築後に設定する。
    stream.dict.set("Filter", Object::name("JBIG2Decode"));
    let img_id = doc.add_object(Object::Stream(stream));

    // ページのリソースに登録。
    let page_id = doc.page_id(0).unwrap();
    let mut resources = doc.page_resources(page_id);
    let mut xobjects = match resources.get("XObject").and_then(|o| o.as_dict().ok()) {
        Some(d) => d.clone(),
        None => Dictionary::new(),
    };
    xobjects.set("Im0", Object::Reference(img_id));
    resources.set("XObject", Object::Dictionary(xobjects));
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Resources", resources);
    doc.append_content_bytes(0, b"q 100 0 0 100 0 0 cm /Im0 Do Q".to_vec())
        .unwrap();

    // 直接描画（JBIG2 統合パスの検証）: ページ全面が黒くなる。
    let pm = doc.render_page(0, 1.0).unwrap();
    let center = pm.pixel(50, 50).unwrap();
    assert!(center[0] < 40, "JBIG2 画像が描画されていない: {:?}", center);

    // 保存→再読込で同じ描画が得られる。
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();
    assert_eq!(pm.pixel(50, 50), pm2.pixel(50, 50));
    assert_eq!(pm.pixel(10, 90), pm2.pixel(10, 90));
}
