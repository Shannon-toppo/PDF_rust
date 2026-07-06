//! Type3 フォント（`/Subtype /Type3`）の描画統合テスト（PDF §9.6.5）。
//!
//! Type3 フォントを PDF オブジェクトとして自前で組み立て、`render_page` で
//! グリフ（= 矩形を塗る CharProc）が描かれることをピクセルで確認する。
//! さらに `to_bytes`→`from_bytes` 往復で同一ピクセルが得られること、
//! `extract_text` に回帰がないことを検証する（`mask_integration.rs`・
//! `smask_integration.rs` と同じ形）。
//!
//! 検証ケース:
//! - `d0` グリフが CharProc 内で指定した色で描かれる
//! - `d1` グリフは CharProc 内の色指定を無視してテキスト塗り色で描かれる
//! - FontMatrix によるスケール（[0.01 …]）で位置・字送りが正しい
//! - 複数文字の字送り
//! - CharProc 欠落コードは読み飛ばして継続
//! - 再帰的な CharProc（自分自身を呼ぶ）で無限ループしない
//! - 保存→再読込の往復一致

use pdf_rust::object::{Dictionary, Object, Stream};
use pdf_rust::Document;

/// Type3 フォントをページ `/Resources /Font /F0` に登録する。
///
/// `char_procs`: グリフ名 → CharProc の中身バイト列。
/// `differences`: `[コード, グリフ名, …]` の `/Differences` 配列。
/// `first_char`/`widths`: `/FirstChar`・`/Widths`（グリフ空間の値）。
/// `font_matrix`: `/FontMatrix`。
fn install_type3_font(
    doc: &mut Document,
    char_procs: &[(&str, Vec<u8>)],
    differences: Vec<Object>,
    first_char: i64,
    widths: Vec<i64>,
    font_matrix: [f64; 6],
) {
    // /CharProcs（グリフ名 → ストリーム）。
    let mut cp_dict = Dictionary::new();
    for (name, body) in char_procs {
        let stream = Stream::new(Dictionary::new(), body.clone());
        let id = doc.add_object(Object::Stream(stream));
        cp_dict.set(*name, Object::Reference(id));
    }

    // /Encoding（Differences のみ）。
    let mut enc = Dictionary::new();
    enc.set("Type", Object::name("Encoding"));
    enc.set("Differences", Object::Array(differences));

    // フォント辞書。
    let mut font = Dictionary::new();
    font.set("Type", Object::name("Font"));
    font.set("Subtype", Object::name("Type3"));
    font.set(
        "FontBBox",
        Object::Array(vec![0.into(), 0.into(), 100.into(), 100.into()]),
    );
    font.set(
        "FontMatrix",
        Object::Array(font_matrix.iter().map(|v| Object::Real(*v)).collect()),
    );
    font.set("CharProcs", Object::Dictionary(cp_dict));
    font.set("Encoding", Object::Dictionary(enc));
    font.set("FirstChar", Object::Integer(first_char));
    font.set(
        "Widths",
        Object::Array(widths.into_iter().map(Object::Integer).collect()),
    );
    // 空の /Resources（CharProc 内でリソースを参照しない）。
    font.set("Resources", Object::Dictionary(Dictionary::new()));

    let font_id = doc.add_object(Object::Dictionary(font));

    let page_id = doc.page_id(0).unwrap();
    let mut resources = doc.page_resources(page_id);
    let mut fonts = match resources.get("Font").and_then(|o| o.as_dict().ok()) {
        Some(d) => d.clone(),
        None => Dictionary::new(),
    };
    fonts.set("F0", Object::Reference(font_id));
    resources.set("Font", Object::Dictionary(fonts));
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Resources", resources);
}

/// `d0` グリフが CharProc 内で指定した色（赤）で描かれる。
/// FontMatrix [0.01 …]、font_size 20 → グリフ空間 0..100 が 0..20 text 単位。
#[test]
fn d0_glyph_colored_by_charproc() {
    let mut doc = Document::new();
    doc.add_page(100.0, 100.0).unwrap();

    // CharProc 'A': d0 幅 100 / 赤で 0 0 100 100 re f。
    let proc_a = b"100 0 d0 1 0 0 rg 0 0 100 100 re f".to_vec();
    install_type3_font(
        &mut doc,
        &[("A", proc_a)],
        vec![Object::Integer(65), Object::name("A")],
        65,
        vec![100],
        [0.01, 0.0, 0.0, 0.01, 0.0, 0.0],
    );

    // テキスト塗り色は青。d0 は CharProc 内の赤指定が有効なので赤で出るはず。
    doc.append_content_bytes(0, b"BT 0 0 1 rg /F0 20 Tf 10 40 Td (A) Tj ET".to_vec())
        .unwrap();

    let pm = doc.render_page(0, 1.0).unwrap();
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();

    // グリフは text 空間 (10,40)-(30,60)。ページ y=50 は device row 50。
    let inside = pm.pixel(20, 50).unwrap();
    assert!(
        inside[0] > 200 && inside[1] < 60 && inside[2] < 60,
        "d0 グリフが赤で描かれていない: {:?}",
        inside
    );
    // グリフ外は白。
    let outside = pm.pixel(5, 50).unwrap();
    assert_eq!(
        outside,
        [255, 255, 255],
        "グリフ外が白でない: {:?}",
        outside
    );

    // 往復一致。
    assert_eq!(pm.pixel(20, 50), pm2.pixel(20, 50));
    assert_eq!(pm.pixel(5, 50), pm2.pixel(5, 50));
}

/// `d1` グリフは CharProc 内の色指定を無視し、テキスト塗り色（青）で描かれる。
#[test]
fn d1_glyph_uses_text_fill_color() {
    let mut doc = Document::new();
    doc.add_page(100.0, 100.0).unwrap();

    // CharProc 'A': d1 幅 100 bbox / 赤を指定するが d1 なので無視される。
    let proc_a = b"100 0 0 0 100 100 d1 1 0 0 rg 0 0 100 100 re f".to_vec();
    install_type3_font(
        &mut doc,
        &[("A", proc_a)],
        vec![Object::Integer(65), Object::name("A")],
        65,
        vec![100],
        [0.01, 0.0, 0.0, 0.01, 0.0, 0.0],
    );

    // テキスト塗り色は青。d1 なので CharProc の赤は無視 → 青で描かれるはず。
    doc.append_content_bytes(0, b"BT 0 0 1 rg /F0 20 Tf 10 40 Td (A) Tj ET".to_vec())
        .unwrap();

    let pm = doc.render_page(0, 1.0).unwrap();
    let bytes = doc.to_bytes().unwrap();
    let reloaded = Document::from_bytes(&bytes).unwrap();
    let pm2 = reloaded.render_page(0, 1.0).unwrap();

    let inside = pm.pixel(20, 50).unwrap();
    assert!(
        inside[2] > 200 && inside[0] < 60 && inside[1] < 60,
        "d1 グリフがテキスト塗り色（青）で描かれていない: {:?}",
        inside
    );
    assert_eq!(pm.pixel(20, 50), pm2.pixel(20, 50));
}

/// 複数文字の字送り: 幅 100（グリフ空間）× FontMatrix 0.01 × font_size 20 = 20 units。
/// 'A' と 'B' が横に 20 units 間隔で並ぶ。
#[test]
fn multiple_glyphs_advance() {
    let mut doc = Document::new();
    doc.add_page(200.0, 100.0).unwrap();

    // 各グリフは左下 0..40 の小さめ矩形（間隔を見分けやすく）。
    let proc_a = b"100 0 d0 1 0 0 rg 0 0 40 40 re f".to_vec();
    let proc_b = b"100 0 d0 0 1 0 rg 0 0 40 40 re f".to_vec();
    install_type3_font(
        &mut doc,
        &[("A", proc_a), ("B", proc_b)],
        vec![Object::Integer(65), Object::name("A"), Object::name("B")],
        65,
        vec![100, 100],
        [0.01, 0.0, 0.0, 0.01, 0.0, 0.0],
    );

    doc.append_content_bytes(0, b"BT /F0 20 Tf 10 40 Td (AB) Tj ET".to_vec())
        .unwrap();

    let pm = doc.render_page(0, 1.0).unwrap();

    // 'A' は text (10,40) 起点、矩形 0..8 units（40*0.01*20=8）。中央 x=14。
    let a_px = pm.pixel(14, 55).unwrap();
    assert!(
        a_px[0] > 200 && a_px[1] < 60,
        "1 文字目 'A' が赤で描かれていない: {:?}",
        a_px
    );
    // 'B' は 20 units 進んだ (30,40) 起点。中央 x=34。
    let b_px = pm.pixel(34, 55).unwrap();
    assert!(
        b_px[1] > 200 && b_px[0] < 60,
        "2 文字目 'B' が緑で描かれていない（字送り不正）: {:?}",
        b_px
    );
    // 2 文字の間（x=24 付近）は白（矩形は 8 units 幅なので隙間がある）。
    let gap = pm.pixel(24, 55).unwrap();
    assert_eq!(gap, [255, 255, 255], "文字間が白でない: {:?}", gap);
}

/// CharProc 欠落コード（Encoding にあるが CharProcs に無い）は読み飛ばして継続。
/// 続く定義済みグリフは正しく描かれる。
#[test]
fn missing_charproc_is_skipped() {
    let mut doc = Document::new();
    doc.add_page(200.0, 100.0).unwrap();

    // 'A'(65) の CharProc のみ用意。'B'(66) は Differences にあるが CharProcs に無い。
    let proc_a = b"100 0 d0 1 0 0 rg 0 0 40 40 re f".to_vec();
    install_type3_font(
        &mut doc,
        &[("A", proc_a)],
        vec![Object::Integer(65), Object::name("A"), Object::name("B")],
        65,
        vec![100, 100],
        [0.01, 0.0, 0.0, 0.01, 0.0, 0.0],
    );

    // "BA": B は欠落で描かれず字送りのみ、A は 20 units 進んだ位置に赤。
    doc.append_content_bytes(0, b"BT /F0 20 Tf 10 40 Td (BA) Tj ET".to_vec())
        .unwrap();

    let pm = doc.render_page(0, 1.0).unwrap();

    // B(1 文字目)の位置は白（描かれない）。
    let b_pos = pm.pixel(14, 55).unwrap();
    assert_eq!(
        b_pos,
        [255, 255, 255],
        "欠落グリフ位置が白でない: {:?}",
        b_pos
    );
    // A(2 文字目)は 20 units 進んだ (30,40) 起点、中央 x=34。
    let a_pos = pm.pixel(34, 55).unwrap();
    assert!(
        a_pos[0] > 200 && a_pos[1] < 60,
        "欠落後の 'A' が赤で描かれていない: {:?}",
        a_pos
    );
}

/// 再帰的な CharProc（自分自身を Type3 テキストとして呼ぶ）で無限ループしない。
/// 深さガードで止まり、panic せず描画が完了する。
#[test]
fn recursive_charproc_terminates() {
    let mut doc = Document::new();
    doc.add_page(100.0, 100.0).unwrap();

    // CharProc 'A' は矩形を描いてから、自分自身（コード 65）を Tj で再帰呼び出し。
    // フォント名 /F0 はページリソースにあり、CharProc の /Resources は空なので
    // ページリソースへフォールバックして解決される。
    let proc_a = b"100 0 d0 1 0 0 rg 0 0 100 100 re f BT /F0 20 Tf 0 0 Td (A) Tj ET".to_vec();
    install_type3_font(
        &mut doc,
        &[("A", proc_a)],
        vec![Object::Integer(65), Object::name("A")],
        65,
        vec![100],
        [0.01, 0.0, 0.0, 0.01, 0.0, 0.0],
    );

    doc.append_content_bytes(0, b"BT 0 0 1 rg /F0 20 Tf 10 40 Td (A) Tj ET".to_vec())
        .unwrap();

    // panic せず完了すればよい（深さガードで停止）。
    let pm = doc.render_page(0, 1.0).unwrap();
    let inside = pm.pixel(20, 50).unwrap();
    assert!(
        inside[0] > 200 && inside[1] < 60,
        "再帰グリフの最初の矩形が赤で描かれていない: {:?}",
        inside
    );
}

/// `extract_text` は Type3 でも回帰しない（字送りが FontMatrix で換算され、
/// ToUnicode 無しでも Differences 由来の文字が出るわけではないが、panic せず
/// 文字列を返せる）。ここでは主にクラッシュしないことを確認する。
#[test]
fn extract_text_no_regression() {
    let mut doc = Document::new();
    doc.add_page(200.0, 100.0).unwrap();

    let proc_a = b"100 0 d0 1 0 0 rg 0 0 40 40 re f".to_vec();
    install_type3_font(
        &mut doc,
        &[("A", proc_a)],
        vec![Object::Integer(65), Object::name("A")],
        65,
        vec![100],
        [0.01, 0.0, 0.0, 0.01, 0.0, 0.0],
    );
    doc.append_content_bytes(0, b"BT /F0 20 Tf 10 40 Td (AAA) Tj ET".to_vec())
        .unwrap();

    // panic しないこと。
    let _ = doc.extract_text(0);
    let spans = doc.extract_text_spans(0);
    // スパンの取得が panic しないこと（内容の詳細はここでは問わない）。
    let _ = spans;
}
