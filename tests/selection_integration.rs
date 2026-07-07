//! 統合テスト: テキスト選択支援 API（Phase 8 選択支援）。
//!
//! 「生成 → to_bytes → from_bytes → スパン抽出 → ヒットテスト/範囲選択」の
//! 往復で、選択位置・選択テキスト・ハイライト矩形の整合性を検証する。

use pdf_rust::selection::{glyph_at, nearest_glyph, select_range, span_at};
use pdf_rust::{Document, SearchOptions, TextOptions, TextPosition};

/// 2 行のテキストを持つ文書を作って往復したものを返す（search_integration と同型）。
fn build_two_line_doc() -> Document {
    let mut doc = Document::new();
    doc.add_page(612.0, 792.0).unwrap();
    doc.add_text(
        0,
        "Hello World\nSecond line",
        &TextOptions {
            size: 12.0,
            x: 72.0,
            y: 720.0,
            ..Default::default()
        },
    )
    .unwrap();
    let bytes = doc.to_bytes().unwrap();
    Document::from_bytes(&bytes).unwrap()
}

/// グリフ箱の中心を突くと glyph_at / nearest_glyph がそのグリフを返す。
#[test]
fn hit_test_roundtrip() {
    let doc = build_two_line_doc();
    let spans = doc.extract_text_spans(0).unwrap();
    assert!(!spans.is_empty());
    for (si, span) in spans.iter().enumerate() {
        for (gi, g) in span.glyphs.iter().enumerate() {
            let cx = (g.bbox[0] + g.bbox[2]) / 2.0;
            let cy = (g.bbox[1] + g.bbox[3]) / 2.0;
            let expect = TextPosition {
                span: si,
                glyph: gi,
            };
            assert_eq!(glyph_at(&spans, cx, cy), Some(expect), "glyph_at {si}:{gi}");
            assert_eq!(
                nearest_glyph(&spans, cx, cy),
                Some(expect),
                "nearest_glyph {si}:{gi}"
            );
        }
        let cx = (span.bbox[0] + span.bbox[2]) / 2.0;
        let cy = (span.bbox[1] + span.bbox[3]) / 2.0;
        assert_eq!(span_at(&spans, cx, cy), Some(si));
    }
    // ページ余白（テキストから遠い点）: glyph_at は None、nearest は吸着する。
    assert_eq!(glyph_at(&spans, 500.0, 100.0), None);
    assert!(nearest_glyph(&spans, 500.0, 100.0).is_some());
}

/// 行を跨ぐ範囲選択: テキストは改行で復元され、矩形は行ごとに分かれる。
#[test]
fn select_across_lines_roundtrip() {
    let doc = build_two_line_doc();
    let spans = doc.extract_text_spans(0).unwrap();
    let line1 = &spans[0];
    assert_eq!(line1.text, "Hello World");

    // "World" の 'W'（index 6）から 2 行目の末尾まで選択する。
    let start = TextPosition { span: 0, glyph: 6 };
    let last_span = spans.len() - 1;
    let end = TextPosition {
        span: last_span,
        glyph: spans[last_span].glyphs.len() - 1,
    };
    let sel = select_range(&spans, start, end);
    assert_eq!(sel.text, "World\nSecond line");
    assert_eq!(sel.rects.len(), 2, "行ごとに 2 矩形になるはず");
    // 1 行目の矩形は 2 行目より上（y が大きい）。
    assert!(sel.rects[0][1] > sel.rects[1][3]);

    // 1 行目の矩形は同じ範囲の検索ハイライト矩形と一致する
    // （どちらも同じグリフ箱の合併なので）。
    let hits = doc
        .search_page(0, "World", &SearchOptions::default())
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hr = hits[0].rects[0];
    let sr = sel.rects[0];
    for k in 0..4 {
        assert!(
            (hr[k] - sr[k]).abs() < 1e-9,
            "rect[{k}]: {} vs {}",
            hr[k],
            sr[k]
        );
    }

    // 起点と終点を逆に渡しても同じ結果。
    let rev = select_range(&spans, end, start);
    assert_eq!(rev.text, sel.text);
    assert_eq!(rev.rects, sel.rects);
}

/// cm によるスケール下でもヒットテストが変換後の位置に追従する。
#[test]
fn selection_respects_ctm() {
    let mut doc = Document::new();
    doc.add_page(612.0, 792.0).unwrap();
    // 2 倍スケールの cm の下にテキストを置く（実際の原点は 200, 600）。
    doc.append_content_bytes(
        0,
        b"q 2 0 0 2 0 0 cm BT /FS1 12 Tf 100 300 Td (scaled) Tj ET Q".to_vec(),
    )
    .unwrap();

    let spans = doc.extract_text_spans(0).unwrap();
    let span = spans.iter().position(|s| s.text == "scaled").unwrap();
    // 先頭グリフ 's' の中心を突く。
    let g = &spans[span].glyphs[0];
    let cx = (g.bbox[0] + g.bbox[2]) / 2.0;
    let cy = (g.bbox[1] + g.bbox[3]) / 2.0;
    assert!(cx > 200.0 && cy > 590.0, "スケール反映済みの座標のはず");
    assert_eq!(
        glyph_at(&spans, cx, cy),
        Some(TextPosition { span, glyph: 0 })
    );

    // 全体を選択するとテキストが往復一致する。
    let end = TextPosition {
        span,
        glyph: spans[span].glyphs.len() - 1,
    };
    let sel = select_range(&spans, TextPosition { span, glyph: 0 }, end);
    assert_eq!(sel.text, "scaled");
    assert_eq!(sel.rects.len(), 1);
    // 矩形はスパンの境界箱と一致する（グリフ箱の合併 = スパン範囲）。
    let eps = 1e-6;
    let b = spans[span].bbox;
    assert!((sel.rects[0][0] - b[0]).abs() < eps && (sel.rects[0][2] - b[2]).abs() < eps);
}
