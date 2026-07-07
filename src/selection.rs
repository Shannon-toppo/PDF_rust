//! テキスト選択支援 API（ビューワーのマウス選択・キャレット用）。
//!
//! [`crate::text::TextSpan`]（位置付きテキスト抽出）を素材に、点→グリフの
//! ヒットテストと、2 位置間の範囲選択（選択テキスト + ハイライト矩形）を
//! 提供する。データフローは:
//!
//! ```text
//! extract_text_spans ──▶ ビューワーがキャッシュ ──▶ nearest_glyph / select_range
//! ```
//!
//! 本モジュールの関数はすべて `&[TextSpan]` を受け取る。マウス移動のたびに
//! 呼ばれる想定なので、ビューワー側で [`crate::Document::extract_text_spans`]
//! の結果をページごとにキャッシュして渡すこと（`Document` 経由の毎回抽出は
//! 性能上避ける）。
//!
//! 座標はページのユーザー空間（原点左下・ポイント単位）で、`/Rotate` は
//! 適用しない（[`crate::text::TextSpan`] と同じ規約）。デバイス座標との
//! 相互変換は呼び出し側の責務。
//!
//! ## 選択の粒度と行ヒューリスティック
//!
//! 選択の最小単位は [`crate::text::SpanGlyph`]（1 コード）。合字や複数文字に
//! デコードされるコードは分割しない。範囲選択のテキスト復元では
//! [`crate::search`] と同じ行判定を使い、同一行の大きな隙間（0.3 em 超）には
//! 空白 1 個、行の境界には改行 1 個を挿入する（検索は照合のため改行も空白に
//! 畳むが、選択はクリップボード用途なので改行を保持する）。

use crate::search::{effective_size, is_same_line, GAP_SPACE_RATIO};
use crate::text::TextSpan;

/// スパン列内のテキスト位置（スパン添字 + グリフ添字）。
///
/// [`crate::Document::extract_text_spans`] が返す列に対する添字の組で、
/// 順序はコンテント順（読み取り順の近似）。`Ord` は `(span, glyph)` の
/// 辞書式比較。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPosition {
    /// スパン添字（`spans[span]`）。
    pub span: usize,
    /// スパン内のグリフ添字（`spans[span].glyphs[glyph]`）。
    pub glyph: usize,
}

/// 範囲選択の結果。
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// 選択テキスト（クリップボード用）。同一行の大きな隙間は空白 1 個、
    /// 行の境界は改行 1 個で復元する。
    pub text: String,
    /// ハイライト矩形 `[x0, y0, x1, y1]` の列（ページのユーザー空間）。
    /// 行ごとにマージ済みで、選択が行を跨ぐ場合は行数分の矩形になる。
    pub rects: Vec<[f64; 4]>,
}

/// 点 `(x, y)` を境界箱に含むスパンを返す（コンテント順で最初の 1 件）。
///
/// どのスパンにも含まれなければ `None`。境界線上は「含む」扱い。
pub fn span_at(spans: &[TextSpan], x: f64, y: f64) -> Option<usize> {
    spans.iter().position(|s| contains(s.bbox, x, y))
}

/// 点 `(x, y)` を境界箱に含むグリフを返す（コンテント順で最初の 1 件）。
///
/// どのグリフにも含まれなければ `None`。スナップが欲しい場合（クリック位置が
/// 行間・行末の余白など）は [`nearest_glyph`] を使う。
pub fn glyph_at(spans: &[TextSpan], x: f64, y: f64) -> Option<TextPosition> {
    for (si, span) in spans.iter().enumerate() {
        for (gi, g) in span.glyphs.iter().enumerate() {
            if contains(g.bbox, x, y) {
                return Some(TextPosition {
                    span: si,
                    glyph: gi,
                });
            }
        }
    }
    None
}

/// 点 `(x, y)` に最も近いグリフを返す（キャレット・ドラッグ選択のスナップ用）。
///
/// 距離は「縦のはみ出し量 → 横のはみ出し量」の 2 段階で比較する。つまり
/// 点を縦範囲に含む行のグリフが常に優先され（行末より右のクリックはその行の
/// 末尾グリフに吸着する）、どの行にも含まれない点は最も近い行へ落ちる。
/// 距離の上限は設けない。グリフが 1 つもなければ `None`。
///
/// キャレットをグリフの前後どちらに置くかは、返った位置の境界箱
/// `spans[p.span].glyphs[p.glyph].bbox` の横中心と `x` の比較で呼び出し側が
/// 決められる。
pub fn nearest_glyph(spans: &[TextSpan], x: f64, y: f64) -> Option<TextPosition> {
    let mut best: Option<(f64, f64, TextPosition)> = None;
    for (si, span) in spans.iter().enumerate() {
        for (gi, g) in span.glyphs.iter().enumerate() {
            let b = g.bbox;
            if !b.iter().all(|v| v.is_finite()) {
                continue;
            }
            let dx = (b[0] - x).max(x - b[2]).max(0.0);
            let dy = (b[1] - y).max(y - b[3]).max(0.0);
            let better = match &best {
                None => true,
                Some((bdy, bdx, _)) => dy < *bdy || (dy == *bdy && dx < *bdx),
            };
            if better {
                best = Some((
                    dy,
                    dx,
                    TextPosition {
                        span: si,
                        glyph: gi,
                    },
                ));
            }
        }
    }
    best.map(|(_, _, p)| p)
}

/// 2 位置の間（両端のグリフを含む）を範囲選択する。
///
/// 位置の順序は自動で正規化するので、ドラッグの起点と現在位置をそのまま
/// 渡せばよい。範囲外の添字は末尾に丸め、グリフを持たないスパンは読み
/// 飛ばす（panic しない）。スパン列が空なら空の [`Selection`] を返す。
pub fn select_range(spans: &[TextSpan], a: TextPosition, b: TextPosition) -> Selection {
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    let mut text = String::new();
    let mut rects: Vec<[f64; 4]> = Vec::new();
    let mut current: Option<[f64; 4]> = None; // 現在行の蓄積矩形
    let mut prev: Option<&TextSpan> = None;

    for (si, span) in spans.iter().enumerate().skip(start.span) {
        if si > end.span {
            break;
        }
        if span.glyphs.is_empty() {
            continue;
        }
        let g0 = if si == start.span {
            start.glyph.min(span.glyphs.len() - 1)
        } else {
            0
        };
        let g1 = if si == end.span {
            end.glyph.min(span.glyphs.len() - 1)
        } else {
            span.glyphs.len() - 1
        };
        if g0 > g1 {
            continue;
        }

        // スパン境界: 検索と同じヒューリスティックで空白/改行を復元する。
        if let Some(p) = prev {
            let size = effective_size(p, span);
            if is_same_line(p, span, size) {
                let gap = span.bbox[0] - p.bbox[2];
                if gap.is_finite() && gap > GAP_SPACE_RATIO * size {
                    text.push(' ');
                }
            } else {
                text.push('\n');
                if let Some(r) = current.take() {
                    rects.push(r);
                }
            }
        }

        for g in &span.glyphs[g0..=g1] {
            text.push_str(&g.text);
            if !g.bbox.iter().all(|v| v.is_finite()) {
                continue;
            }
            match &mut current {
                Some(acc) => {
                    acc[0] = acc[0].min(g.bbox[0]);
                    acc[1] = acc[1].min(g.bbox[1]);
                    acc[2] = acc[2].max(g.bbox[2]);
                    acc[3] = acc[3].max(g.bbox[3]);
                }
                None => current = Some(g.bbox),
            }
        }
        prev = Some(span);
    }
    if let Some(r) = current {
        rects.push(r);
    }
    Selection { text, rects }
}

/// 軸平行境界箱 `[x0, y0, x1, y1]` が点を含むか（境界含む）。
fn contains(b: [f64; 4], x: f64, y: f64) -> bool {
    x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::SpanGlyph;

    /// テスト用スパン: 原点 `(x, y)`（左下）、フォントサイズ `fs`、
    /// 1 文字 = fs/2 幅の等幅でグリフ箱を並べる（search.rs と同型）。
    fn span(text: &str, x: f64, y: f64, fs: f64) -> TextSpan {
        let w = fs * 0.5;
        let glyphs: Vec<SpanGlyph> = text
            .chars()
            .enumerate()
            .map(|(i, ch)| SpanGlyph {
                text: ch.to_string(),
                bbox: [x + i as f64 * w, y, x + (i + 1) as f64 * w, y + fs],
            })
            .collect();
        let n = text.chars().count() as f64;
        TextSpan {
            text: text.into(),
            bbox: [x, y, x + n * w, y + fs],
            font_size: fs,
            glyphs,
        }
    }

    fn pos(span: usize, glyph: usize) -> TextPosition {
        TextPosition { span, glyph }
    }

    /// glyph_at: グリフ箱の内側でヒットし、外側は None。
    #[test]
    fn glyph_at_hit_and_miss() {
        // "abc" @ (0,0), fs=10 → 各グリフ幅 5。
        let spans = vec![span("abc", 0.0, 0.0, 10.0)];
        assert_eq!(glyph_at(&spans, 7.5, 5.0), Some(pos(0, 1)));
        assert_eq!(glyph_at(&spans, 0.0, 0.0), Some(pos(0, 0))); // 境界含む
        assert_eq!(glyph_at(&spans, 20.0, 5.0), None); // 右外
        assert_eq!(glyph_at(&spans, 7.5, 11.0), None); // 上外
        assert_eq!(glyph_at(&[], 0.0, 0.0), None);
    }

    /// span_at: スパン境界箱でのヒットテスト。
    #[test]
    fn span_at_hit_and_miss() {
        let spans = vec![span("ab", 0.0, 100.0, 10.0), span("cd", 0.0, 80.0, 10.0)];
        assert_eq!(span_at(&spans, 5.0, 105.0), Some(0));
        assert_eq!(span_at(&spans, 5.0, 85.0), Some(1));
        assert_eq!(span_at(&spans, 5.0, 95.0), None); // 行間
    }

    /// nearest_glyph: 行末より右は同じ行の末尾へ、行間は近い行へ吸着する。
    #[test]
    fn nearest_glyph_snaps() {
        // 1 行目 "ab"（y=100..110）、2 行目 "cdefgh"（y=80..90、横に長い）。
        let spans = vec![
            span("ab", 0.0, 100.0, 10.0),
            span("cdefgh", 0.0, 80.0, 10.0),
        ];
        // 1 行目の縦範囲内で行末より右 → 2 行目の直上のグリフではなく
        // 1 行目の末尾グリフ（縦のはみ出し 0 を優先）。
        assert_eq!(nearest_glyph(&spans, 25.0, 105.0), Some(pos(0, 1)));
        // 行間（y=95）: 縦のはみ出しが小さい方（等距離なら先勝ち）。
        assert_eq!(nearest_glyph(&spans, 2.0, 96.0), Some(pos(0, 0)));
        assert_eq!(nearest_glyph(&spans, 2.0, 94.0), Some(pos(1, 0)));
        // ページ余白の遠い点でも最近傍を返す（上限なし）。
        assert_eq!(nearest_glyph(&spans, 500.0, 0.0), Some(pos(1, 5)));
        // グリフが 1 つもなければ None。
        assert_eq!(nearest_glyph(&[], 0.0, 0.0), None);
    }

    /// グリフ箱の内側なら glyph_at と nearest_glyph が一致する。
    #[test]
    fn nearest_matches_glyph_at_inside() {
        let spans = vec![span("xyz", 10.0, 50.0, 12.0)];
        for &(x, y) in &[(11.0, 51.0), (16.0, 60.0), (27.0, 55.0)] {
            let hit = glyph_at(&spans, x, y);
            assert!(hit.is_some());
            assert_eq!(hit, nearest_glyph(&spans, x, y));
        }
    }

    /// スパン内の範囲選択: テキストと単一矩形（グリフ箱の合併）。
    #[test]
    fn select_within_span() {
        let spans = vec![span("Hello", 0.0, 0.0, 10.0)];
        let sel = select_range(&spans, pos(0, 1), pos(0, 3));
        assert_eq!(sel.text, "ell");
        assert_eq!(sel.rects, vec![[5.0, 0.0, 20.0, 10.0]]);
        // 1 グリフだけの選択。
        let sel = select_range(&spans, pos(0, 4), pos(0, 4));
        assert_eq!(sel.text, "o");
        assert_eq!(sel.rects.len(), 1);
    }

    /// 起点と終点が逆でも同じ結果になる（ドラッグの向き非依存）。
    #[test]
    fn select_reversed_positions() {
        let spans = vec![span("Hello", 0.0, 0.0, 10.0)];
        let fwd = select_range(&spans, pos(0, 1), pos(0, 3));
        let rev = select_range(&spans, pos(0, 3), pos(0, 1));
        assert_eq!(fwd.text, rev.text);
        assert_eq!(fwd.rects, rev.rects);
    }

    /// 同一行の大きな隙間には空白 1 個を復元する（矩形は 1 行分にマージ）。
    #[test]
    fn select_across_gap_inserts_space() {
        // "AB"（x=0..10）と "CD"（x=20..30）: 隙間 10pt > 0.3 × 10pt。
        let spans = vec![span("AB", 0.0, 0.0, 10.0), span("CD", 20.0, 0.0, 10.0)];
        let sel = select_range(&spans, pos(0, 0), pos(1, 1));
        assert_eq!(sel.text, "AB CD");
        assert_eq!(sel.rects, vec![[0.0, 0.0, 30.0, 10.0]]);
        // 隙間なしの連結（"He" + "llo"）は空白を入れない。
        let spans = vec![span("He", 0.0, 0.0, 10.0), span("llo", 10.0, 0.0, 10.0)];
        let sel = select_range(&spans, pos(0, 0), pos(1, 2));
        assert_eq!(sel.text, "Hello");
        assert_eq!(sel.rects.len(), 1);
    }

    /// 行を跨ぐ選択: 改行 1 個を復元し、矩形は行ごとに分かれる。
    #[test]
    fn select_across_lines() {
        let spans = vec![span("one", 0.0, 100.0, 10.0), span("two", 0.0, 80.0, 10.0)];
        let sel = select_range(&spans, pos(0, 1), pos(1, 1));
        assert_eq!(sel.text, "ne\ntw");
        assert_eq!(sel.rects.len(), 2);
        assert_eq!(sel.rects[0][1], 100.0); // 1 行目
        assert_eq!(sel.rects[1][1], 80.0); // 2 行目
    }

    /// 範囲外の添字は末尾へ丸め、空スパンは読み飛ばす（panic しない）。
    #[test]
    fn select_out_of_range_is_clamped() {
        let mut spans = vec![span("ab", 0.0, 0.0, 10.0)];
        // グリフを持たないスパンを挟む。
        spans.push(TextSpan {
            text: String::new(),
            bbox: [0.0; 4],
            font_size: 0.0,
            glyphs: Vec::new(),
        });
        spans.push(span("cd", 0.0, -20.0, 10.0));
        let sel = select_range(&spans, pos(0, 0), pos(99, 99));
        assert_eq!(sel.text, "ab\ncd");
        // 開始スパンが範囲外なら空。
        let sel = select_range(&spans, pos(99, 0), pos(99, 5));
        assert!(sel.text.is_empty() && sel.rects.is_empty());
        // 空のスパン列でも panic しない。
        let sel = select_range(&[], pos(0, 0), pos(1, 1));
        assert!(sel.text.is_empty() && sel.rects.is_empty());
    }
}
