//! `/Mask`（ステンシルマスク・カラーキーマスク）統合テスト。
//!
//! 画像 XObject に `/Mask` を付けて描画し、指定領域が透明化される（下地が
//! 透けて見える）ことをピクセルで確認する。さらに `to_bytes`→`from_bytes`
//! 往復で同一ピクセルが得られることを検証する（`ccitt_integration.rs`・
//! `jbig2_integration.rs` と同じ形）。

use pdf_rust::object::{Dictionary, Object, Stream};
use pdf_rust::Document;

/// ページに 1 個の画像 XObject を `/Im0` として載せ、ページ全面へ描く。
/// 背景は白（既定）なので、透明化されたピクセルは白のまま残る。
fn build_page_with_image(doc: &mut Document, img: Stream) {
    doc.add_page(100.0, 100.0).unwrap();
    let img_id = doc.add_object(Object::Stream(img));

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
}

/// 2x1 RGB 画像 + 2x1 ステンシル /Mask（左可視・右を抜く）。
/// 抜かれた右半分は下地の白が見える。
#[test]
fn stencil_mask_renders_transparent_region() {
    let mut doc = Document::new();

    // マスク: 2x1 ImageMask、ビット列 0b01 → px0=可視, px1=抜く。
    let mut m_dict = Dictionary::new();
    m_dict.set("Width", Object::Integer(2));
    m_dict.set("Height", Object::Integer(1));
    m_dict.set("ImageMask", Object::Boolean(true));
    let mask = Stream::new(m_dict, vec![0b0100_0000u8]);

    // ベース: 2x1 赤・赤（全面赤）。
    let mut d = Dictionary::new();
    d.set("Type", Object::name("XObject"));
    d.set("Subtype", Object::name("Image"));
    d.set("Width", Object::Integer(2));
    d.set("Height", Object::Integer(1));
    d.set("BitsPerComponent", Object::Integer(8));
    d.set("ColorSpace", Object::name("DeviceRGB"));
    d.set("Mask", Object::Stream(mask));
    let img = Stream::new(d, vec![255u8, 0, 0, 255, 0, 0]);

    build_page_with_image(&mut doc, img);

    let pm = doc.render_page(0, 1.0).unwrap();
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();

    // ページ座標: PDF 原点は左下。画像行 0 は上端。y=50 の中段で確認。
    // 左 1/4（x=25）は赤、右 3/4（x=75）は抜かれて下地の白。
    let left = pm.pixel(25, 50).unwrap();
    let right = pm.pixel(75, 50).unwrap();
    assert!(left[0] > 200 && left[1] < 60, "左は赤: {:?}", left);
    assert!(
        right[0] > 200 && right[1] > 200 && right[2] > 200,
        "右は下地の白（抜き）: {:?}",
        right
    );

    // 往復一致。
    assert_eq!(pm.pixel(25, 50), pm2.pixel(25, 50));
    assert_eq!(pm.pixel(75, 50), pm2.pixel(75, 50));
}

/// カラーキー /Mask: 赤をキーで抜く。抜かれた領域は下地の白が見える。
#[test]
fn color_key_mask_renders_transparent_region() {
    let mut doc = Document::new();

    // 2x1 RGB: 左=赤（抜く対象）, 右=青（残す）。
    let mut d = Dictionary::new();
    d.set("Type", Object::name("XObject"));
    d.set("Subtype", Object::name("Image"));
    d.set("Width", Object::Integer(2));
    d.set("Height", Object::Integer(1));
    d.set("BitsPerComponent", Object::Integer(8));
    d.set("ColorSpace", Object::name("DeviceRGB"));
    d.set(
        "Mask",
        Object::Array(vec![
            Object::Integer(250),
            Object::Integer(255),
            Object::Integer(0),
            Object::Integer(5),
            Object::Integer(0),
            Object::Integer(5),
        ]),
    );
    let img = Stream::new(d, vec![255u8, 0, 0, 0, 0, 255]);

    build_page_with_image(&mut doc, img);

    let pm = doc.render_page(0, 1.0).unwrap();
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();

    let left = pm.pixel(25, 50).unwrap();
    let right = pm.pixel(75, 50).unwrap();
    assert!(
        left[0] > 200 && left[1] > 200 && left[2] > 200,
        "左（赤）は抜かれて白: {:?}",
        left
    );
    assert!(right[2] > 200 && right[0] < 60, "右は青が残る: {:?}", right);

    assert_eq!(pm.pixel(25, 50), pm2.pixel(25, 50));
    assert_eq!(pm.pixel(75, 50), pm2.pixel(75, 50));
}

/// 壊れた /Mask（参照先が ImageMask でない）は無視され、不透明のまま描く。
#[test]
fn broken_mask_renders_opaque() {
    let mut doc = Document::new();

    // ImageMask フラグの無い普通のストリームを /Mask に指定 → 無効。
    let mut m_dict = Dictionary::new();
    m_dict.set("Width", Object::Integer(2));
    m_dict.set("Height", Object::Integer(1));
    m_dict.set("BitsPerComponent", Object::Integer(8));
    m_dict.set("ColorSpace", Object::name("DeviceGray"));
    let mask = Stream::new(m_dict, vec![0u8, 255]);

    let mut d = Dictionary::new();
    d.set("Type", Object::name("XObject"));
    d.set("Subtype", Object::name("Image"));
    d.set("Width", Object::Integer(2));
    d.set("Height", Object::Integer(1));
    d.set("BitsPerComponent", Object::Integer(8));
    d.set("ColorSpace", Object::name("DeviceRGB"));
    d.set("Mask", Object::Stream(mask));
    let img = Stream::new(d, vec![255u8, 0, 0, 255, 0, 0]);

    build_page_with_image(&mut doc, img);

    let pm = doc.render_page(0, 1.0).unwrap();
    // 全面赤のまま（抜きが起きない）。
    let left = pm.pixel(25, 50).unwrap();
    let right = pm.pixel(75, 50).unwrap();
    assert!(left[0] > 200 && left[1] < 60, "左は赤: {:?}", left);
    assert!(
        right[0] > 200 && right[1] < 60,
        "右も赤（不透明）: {:?}",
        right
    );
}
