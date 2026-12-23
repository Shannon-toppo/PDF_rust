# PDF ビューワー実装計画

`pdf_rust` を土台に PDF ビューワーを構築するための不足機能の棚卸しとフェーズ計画。
（作成: 2026-06-10、最終更新: 2026-07-06。現状調査に基づく。進捗に応じて各フェーズのチェックボックスを更新すること）

## 前提（委譲時も必ず守る制約）

- **依存クレートゼロ**（標準ライブラリのみ）。ユーザーの明示的な許可なしにクレートを追加しない。
- コメント・doc コメント・ドキュメントは日本語。
- パース系・描画系は **panic しない**（壊れた PDF は描けるだけ描く）。未対応の演算子・機能は無視して継続する。
- フォント・画像など外部由来データは信頼できない入力として checked 演算と `data.get(..)` のみ使用。
- テストベクタは実装から逆算せず外部ツールで生成する。
- 公開 API を変えたら `README.md` / `REFERENCE.md` を同期する。

## 現状の不足機能（調査結果サマリ）

ライブラリは「パース・テキスト抽出・編集・書き出し」までで、**ラスタライザが存在しない**。

- `content.rs` は演算子列への分解まで（解釈する状態機械はテキスト抽出用の部分実装のみ）
- `truetype.rs` の `glyph_data(gid)` は glyf 生バイトを返すだけ。アウトラインのデコードは未実装
- インライン画像（`BI...EI`）はデータを読み飛ばして破棄している
- `extract_text` は座標なしの `String`（テキスト選択・検索ハイライトに使えない）
- 画像デコーダ（DCT/JPX/CCITT/JBIG2）、暗号化、CFF/Type1、シェーディング、透明度、注釈は非対応

## モデル委譲の方針

各フェーズに「委譲可否」を付した。判断基準:

- **Sonnet 可**: 仕様が明確で、既存のテスト規約（往復テスト・外部ベクタ比較）で機械的に検証できる作業。
- **Opus 可**: アルゴリズム設計の裁量が大きい、または複数モジュールにまたがる統合・リファクタを含む作業。
- **委譲非推奨**: 自動検証が難しく目視確認が必須、もしくは設計判断がプロジェクト方針に直結する作業。

委譲する場合は、本ファイルの「前提」節と該当フェーズの記述、`CLAUDE.md` を必ずプロンプトに含めること。
大きなフェーズは下記の分割単位ごとに別タスクとして渡すのが安全。

---

## Phase 1: ラスタライザ基盤 — 規模: 大 ✅ 完了（2026-06-11）

新モジュール `render/`（`pixmap.rs` / `path.rs` / `raster.rs` / `state.rs`）。

- [x] `Pixmap`（RGBA バッファ）と PNG 書き出し（既存 stored-block zlib を流用）。BMP は PNG で十分なため取りやめ
- [x] パス構築（`m` `l` `c` `v` `y` `re` `h`）とベジェ平坦化
- [x] スキャンライン塗り（nonzero / even-odd）+ アンチエイリアス（縦 4x サブスキャン + 横解析的被覆）
- [x] ストローク生成（線幅・キャップ・ジョイン・マイター制限・ダッシュ → 塗りパス変換）
- [x] グラフィックス状態機械（`q`/`Q`/`cm`、色 `rg`/`g`/`k`/`sc(n)`、`gs` の線パラメータ、Form XObject `Do` 再帰）
- [x] クリッピングパス（`W`/`W*`、Mask 交差方式）
- [x] 公開 API: `doc.render_page(index, scale) -> Pixmap`（/Rotate・MediaBox 正規化・巨大サイズのガード込み）

検証済み: ユニット 28 + 統合 8 テスト、WinRT `Windows.Data.Pdf` との目視比較で
矩形・線・ベジェ・ダッシュ・クリップの描画一致を確認（2026-06-11）。
副産物: `parse_content`/`parse_tounicode_cmap` の未終端文字列での無限ループを修正
（lexer は EOF で文字列を閉じる + 呼び出し側に前進ガード）。

実績: Pixmap は Fable、path/raster と state/統合は Opus へ委譲（各 1 タスク、引き継ぎ事項を
プロンプトに明記する方式が有効だった）。

**委譲**: Pixmap/PNG 出力・ベジェ平坦化は **Sonnet 可**（仕様明確・単体検証容易）。
スキャンライン塗り・AA・ストロークのアルゴリズム本体は **Opus 推奨**
（品質判断と数値安定性の裁量が大きい）。状態機械と API 統合は **Opus 可**。

## Phase 2: テキスト描画 — 規模: 大 ✅ 完了（2026-06-11）

- [x] `truetype.rs` に glyf アウトラインデコーダ（単純グリフ: 点列/フラグ/2次ベジェ、composite: 行列合成。
      点数/輪郭数/composite 展開後セグメント数に上限を設けた）
- [x] アウトライン → Phase 1 のパス塗りへの接続（`render/text.rs` 新設 + `state.rs` に全テキスト演算子。
      2次→3次ベジェ昇格。字送り計算は `text.rs` の `WidthSource`/`split_codes` を pub(crate) 共有）
- [x] 非埋め込みフォントのシステムフォント代替（標準 14 → arial/times/cour、CJK → msgothic/YuGothM 等。
      不明名は FontDescriptor Flags の Serif/FixedPitch で振り分け）
- [x] 描画用エンコーディング: `/Differences`、MacRoman、symbolic cmap (3,0)/(1,0)、`/CIDToGIDMap`
      （ストリーム形式含む）。`encoding.rs` 新設（Standard/MacRoman 表 + AGL サブセット）
- [x] `text.rs` の共通化リファクタ（状態機械の完全統合ではなく、コード分解と幅計算を共有する方式を採用。
      抽出側の改行/空白ヒューリスティックはレンダラと要件が異なるため分離のままが妥当と判断）

検証済み: 自前生成（hello.pdf / japanese.pdf）+ Edge `--headless --print-to-pdf` 素材を
WinRT `Windows.Data.Pdf` 出力と目視比較し、字形・位置・改行の一致を確認（2026-06-11、
比較スクリプト `winrt_render.ps1` をリポジトリに追加）。新規テスト: truetype ユニット 8 +
encoding 6 + render/text 6 + render 統合 5（標準代替・埋め込み往復・日本語・Tr3 不可視・耐故障）。

実績: 3 タスクに分割して Opus へ委譲（①glyf デコーダ + symbolic cmap、②encoding 表、
③レンダラ統合。①②は並列、③は ①② の API を引き継ぎ事項としてプロンプトに明記）。
既知の制限: CFF/Type1 はシステムフォント代替で近似（代替無しは字送りのみ）、
`Tr` 4–7 のクリップ成分は無視、Type0 の Encoding は Identity 扱い。
（Type3 フォントは Phase 6 で対応済み — 下記参照）

## Phase 3: 画像と色 — 規模: 大（JPEG が大半） ✅ 完了（2026-06-11）

- [x] JPEG (DCTDecode) baseline デコーダ → 後続で progressive（`filters/dct.rs`。
      SOF0/SOF1、サンプリング 4:4:4〜4:1:1、リスタートマーカー、YCbCr/YCCK・Adobe APP14。
      progressive/12bit は明示エラー）
- [x] 画像 XObject 描画（`render/image.rs`。BitsPerComponent 1/2/4/8/16、`/Decode`、
      ImageMask、SMask、ExtGState `/ca`。CTM 逆写像 + 双線形/最近傍サンプリング）
- [x] インライン画像のデータ保持化（BI 演算 = `[辞書, 生データ]` の 2 オペランド。
      フィルタなしは /W /H /BPC から長さ計算して偽 EI を回避）と描画
- [x] 色空間: DeviceCMYK→RGB、Indexed、ICCBased（近似）、Separation/DeviceN、CalRGB/Lab
      （`render/colorspace.rs`。`cs`/`scn` も色空間ベースの解釈に対応）
- [x] PDF 関数インタプリタ（`function.rs`。Type 0/2/3/4。Type 4 は PostScript 電卓のミニ評価器）

検証済み: JPEG は .NET System.Drawing で外部生成した 7 フィクスチャ（`tests/fixtures/`、
再生成スクリプト同梱）との誤差比較で max diff ≤ 3 / 平均 ≤ 0.21。切り詰め・ランダム破壊で
panic しないことを確認。Edge `--print-to-pdf` の JPEG+PNG 入り PDF を WinRT と目視比較し
一致を確認（2026-06-11）。新規テスト: function 24 + dct ユニット 12 + 統合 10 +
colorspace 21 + state 2 + image 14 + render 統合 8。

実績: 5 タスクに分割して委譲（第 1 波並列: ①関数=Sonnet、②JPEG=Opus、③インライン
画像=Sonnet → 第 2 波: ④色空間=Sonnet → 第 3 波: ⑤描画統合=Opus）。並列時に
`git stash` 誤実行と `filters/mod.rs` の上書き競合が発生（復旧済み）。**同一ファイルを
触り得るタスクの並列実行は避け、編集可能ファイルをプロンプトで明示する**こと。
既知の制限: /Mask（ステンシル・カラーキー）、progressive JPEG、JPX/CCITT/JBIG2、
画像境界の AA は未対応（読み飛ばし）。

## Phase 4: ビューワー機能（描画以外）— 規模: 中 ✅ 完了（2026-06-11）

Phase 1–3 と独立。並行作業可能。

- [x] 位置付きテキスト抽出: `extract_text_spans(index) -> Vec<TextSpan { text, bbox, font_size }>`
      （`text.rs` に独立した状態機械を追加。抽出側の改行/空白ヒューリスティックとは
      分離し、1 表示演算 = 1 スパン。bbox は FontDescriptor の Ascent/Descent
      （無ければ 0.8/-0.2 em 近似）から推定。cm・Form /Matrix の CTM 合成済み）
- [x] しおり（/Outlines ツリー）読み取り API: `doc.outlines() -> Vec<OutlineItem>`
- [x] リンク注釈と移動先: `doc.page_links(index) -> Vec<Link>`（GoTo/URI、明示宛先
      配列 + 古典 /Dests 辞書 + /Names /Dests 名前ツリーの解決。新モジュール
      `interactive.rs`）
- [x] ページラベル（/PageLabels）: `doc.page_label(index)`（D/R/r/A/a・/P・/St、
      数値ツリーの /Kids 再帰対応）
- [x] 注釈の外観描画（`/AP` `/N` の BBox×Matrix → /Rect 写像で Form XObject 同様に
      実行。/AS 状態辞書・Hidden/NoView フラグ・Popup 除外に対応）

検証済み: `interactive.rs` ユニット 8 + 統合 6（スパン往復・CTM 反映・しおり/リンク/
ラベル往復・外観描画のピクセル検証・Hidden 非描画・/AS 選択）。しおり自己参照・
名前ツリー循環で無限ループしないことをテストで確認（2026-06-11）。

実績: 委譲なしで直接実装（1 セッション、全 5 項目 + ドキュメント同期）。
既知の制限: 外観は /N のみ（/D・/R は無視）、GoToR・Launch・JavaScript アクションは
未対応（無視）、スパンの bbox はグリフ実測ではなくメトリクス推定。

**委譲**: しおり・リンク・ページラベルは **Sonnet 可**（辞書の走査が主体）。
位置付き抽出は **Opus 推奨**（`text.rs` の改行/空白ヒューリスティックとの整合が必要）。

## Phase 5: GUI シェル — 規模: 中 ✅ 完了（2026-06-11、別リポジトリ）

**別リポジトリ `../PDF_Viewer_rust` として実装済み**（Win32 生 FFI、依存は
`pdf_rust`（path 指定）のみ。`main.rs` + `win32.rs`）。本ライブラリの責務は
画像出力（`render_page`）までとし、GUI はビューワー側が持つ分担で確定。

- [x] ウィンドウ生成・メッセージループ・ページ描画表示
- [x] スクロール・ズーム・ページ送り
- [x] （Phase 4 連携）リンク・しおり・ページラベルの利用
- [ ] テキスト選択は未完（グリフ単位ヒットテストが必要 → Phase 8）

ビューワー実装で判明したライブラリ側の不足は
`../PDF_Viewer_rust/MISSING_FEATURES.md` に棚卸し済み。その内容を
Phase 7（性能・制御）・Phase 8（検索・選択）として本計画に取り込んだ。

**委譲**: **委譲非推奨**（unsafe FFI が大量で自動検証が困難。動作確認が目視必須）。

## Phase 6: 実世界カバレッジ拡大 — 規模: 特大・継続的

優先順: CFF → 暗号化（空パスワード優先）→ シェーディング → 透明度 → CCITT。
「手元の実 PDF が表示できない」事例ドリブンで進める。
現状: CFF・暗号化・シェーディング・透明度・CCITT・JBIG2・progressive JPEG まで完了
（2026-06-20。JBIG2 は描画パスの配線漏れがあり 2026-07-06 に修正 — 下記セッション 5 参照）。

- [x] CFF/Type1 チャーストリング解釈（実世界 PDF の多数派。3,000–5,000 行級）
      — `src/cff.rs`（CFF パーサ + Type 2 解釈器）と `src/cff_strings.rs`
      （SID 標準文字列表 391 件）。OTTO sfnt の `CFF ` テーブル経由と
      `/FontFile3`（`OpenType` / `Type1C` / `CIDFontType0C`）経由の両方を
      `TrueTypeFont` 経由でレンダラから扱える。Type 2 演算子は hstem/vstem・
      hintmask・rrcurveto・hvcurveto/vhcurveto/vvcurveto/hhcurveto・rcurveline/
      rlinecurve・flex/hflex/hflex1/flex1・callsubr/callgsubr・seac 互換の
      endchar まで対応。CharstringType 2 のみ受け付け、Type1 eexec（旧式）と
      CFF2 は明示的に拒否する。検証: cff::tests（10）+ tests/cff_integration.rs
      で OTTO sfnt（Source Han Sans JP）の `'A'` / `'あ'` の outline デコードを
      確認
- [x] Type3 フォント（コンテントストリームの再帰描画）（2026-07-06）—
      `/Subtype /Type3` をレンダラで描画（PDF §9.6.5）。`render/text.rs` の
      `RenderFont` に `Type3Data`（`/FontMatrix`・`/CharProcs`・`/Encoding`
      `/Differences` の code→グリフ名・`/Resources`）を追加し、`render/state.rs`
      の `show_text` が Type3 を検出して `draw_type3_glyph` へ分岐する。CharProc は
      「FontMatrix × テキストレンダリング行列（Tfs·Th・Trise・Tm・CTM 合成）」の
      下で **Form XObject の `Do` と同じ再帰機構**（既存の `MAX_XOBJECT_DEPTH`
      深さガードに相乗り）でコンテントストリームとして実行する。`d0` は色付き
      グリフ（CharProc 内の色演算が有効）、`d1` は形状のみグリフで CharProc 内の
      色・画像・シェーディング演算子（`is_color_or_image_op`）を無視して
      テキスト状態の塗り色で描く（`type3_color_locked` フラグ）。字送りは
      `/Widths`（グリフ空間）を FontMatrix の水平スケールで em 換算する
      （`text.rs` の `type3_width_scale` を `WidthSource::load_widths` で適用。
      描画側・抽出側で共通）。CharProc 実行のリソースはフォントの `/Resources`、
      無ければ呼び出し元（ページ／Form）へフォールバック。`Tr` 3/7（不可視）と
      整合。CharProc 欠落・不正 FontMatrix は読み飛ばして継続。
      簡略化: `d1` の bbox（llx lly urx ury）によるクリップは省略した（描画結果は
      bbox 内に収まる想定）。`/Encoding` は `/Differences` のみ解釈（基底
      エンコーディング名から CharProcs 名への写像は行わない。実 Type3 は
      Differences で全コードを定義するのが通例）。検証:
      `tests/type3_integration.rs` 6（d0 色付き・d1 テキスト色・字送り・欠落
      読み飛ばし・再帰終了・往復一致・抽出回帰なし）
- [x] 暗号化 PDF: RC4/AES-128/AES-256 + MD5/SHA-2 自前実装（2026-06-19 完了。
      V1/R2・V2/R3・V4/R4（RC4-128 / AESV2）・V5/R6（AESV3）に対応。
      ユーザーパスワード認証で復号、再保存は平文化。`tests/fixtures/gen_encrypted_pdfs.py`
      で PyMuPDF から 4 種のフィクスチャを生成し、`extract_text` の一致で検証。
      R6 ハードンドハッシュの終了条件は仕様の文言と Acrobat/mupdf 実装で
      ラウンド番号の indexing が違うため、1-indexed 解釈を採用。
      2026-12-24 に V5/R5（Acrobat 9 の暫定方式）を追加し、平文のまま置かれた
      メタデータ（`/EncryptMetadata false`・`/Crypt` `/Identity`）を復号して
      壊していた問題を修正。どちらも MuPDF では書き出せないため、フィクスチャは
      同スクリプトが OpenSSL で組み立て、MuPDF で開けることを確認して保存する）
- [x] シェーディング（`sh`、axial/radial）・タイリングパターン（2026-06-19 完了。
      Type 2 (Axial)・Type 3 (Radial) の評価器を `render/shading.rs` に追加し、
      `sh` 演算子と `scn /PatternName`（Pattern 色空間）を `render/state.rs` で
      統合。Tiling (PatternType 1) は BBox を 1:1 でラスタライズして
      `xstep/ystep` で繰り返しサンプリング、Shading (PatternType 2) は
      パターン Matrix × CTM の逆写像で点ごとに shade。Type 1 関数ベースと
      Type 4–7 メッシュは読み飛ばし、uncolored Tiling の色注入は近似のみ。
      検証: 軸/放射の両端色、scn パターン経由の矩形塗り、タイリング繰り返し、
      不正な sh 名の no-op、`to_bytes`→`from_bytes` 往復のピクセル一致を確認）
- [x] 透明度（ExtGState `CA`/`ca`、ブレンドモード、透明グループ）（2026-06-19 完了。
      `/ca`（既存）と `/CA` を `GraphicsState` に拡張し、塗り・線・パターン・
      シェーディング・画像・グリフ描画のすべてに不透明度を反映。`/BM` の
      ブレンドモードを `BlendMode` 列挙体（分離可能 12 種 + 非分離可能
      Hue/Saturation/Color/Luminosity）として `render/blend.rs` に実装し、
      `Pixmap::blend_pixel_with` でピクセル単位に B(Cb,Cs) を適用する。
      透明グループ（Form XObject の `/Group <</S /Transparency>>`）は
      `Pixmap::new_transparent` で同サイズのオフスクリーンを `Renderer` の
      `offscreens` スタックに積み、内部の描画をそこへ蓄積してから離脱時に
      `composite_from` で Do 呼び出し時点の `/ca`・`/BM`・クリップで親へ
      合成する（PDF §11.3.4 の合成式）。検証: blend ユニット 7 + pixmap
      ユニット 4（不透明/透明バッファの合成、composite_from）+ state
      ユニット 4（`/ca`・`/CA`・`/BM Multiply`・透明グループの 1 単位合成）。
      isolated/knockout の細部は isolated 扱い相当のみ。ExtGState の `/SMask` は
      当時は無視としたが 2026-07-06 に対応済み — 下記「ExtGState `/SMask`」参照）
- [x] CCITTFaxDecode（スキャン文書）— `src/filters/ccitt.rs`。T.4 1D (MH)・
      T.4 2D (MR)・T.6 (MMR) の全方式を 1 つのデコーダで処理する。`/K`
      `Columns` `Rows` `EndOfBlock` `EndOfLine` `EncodedByteAlign` `BlackIs1`
      の DecodeParms に対応。1bpp パックビットを出力し、画像 XObject /
      ImageMask の双方で `decode_image` パスから利用可能。拡張 1D/2D
      （uncommon）と JBIG2Decode は明示的に拒否。検証: ccitt ユニット 22
      + 統合 9（フィルタ単体・配列フィルタ・略号 `/CCF`・XObject 描画・
      ImageMask 描画・全黒行・保存→再読込で同一ピクセル）。JBIG2 は
      仕様が極めて大きく（MQ コーダ・generic / text / halftone region・
      symbol dictionary）、本プロジェクトの「依存ゼロ + フルスクラッチ」
      方針では別 Phase に切り出すのが妥当としてここではスコープ外
- [x] JBIG2Decode（スキャン文書、`/Filter /JBIG2Decode`）— ITU-T T.88 /
      ISO 14492。算術経路の主要セグメント（Generic / Symbol / Text /
      Refinement / Pattern / Halftone）に対応（2026-06-20 完了）。
      - セッション 1（2026-06-20、完了）: 基盤
        （`bitmap`/`reader`/`mq`/`huffman`/`segment`/`page`/`mod`）。
        セグメントヘッダのパース + ページ情報セグメント + MQ 算術復号器
        （T.88 Annex E）+ Huffman 復号エンジン（標準テーブル B.1 のみ）+
        `/JBIG2Globals` の resolver 経由解決。最小ストリーム（ページ情報だけ）
        を背景一様画像として返す
      - セッション 2（2026-06-20、完了）: Generic region
        （`generic_region.rs`）。MMR (T.6) 経路は `ccitt::decode` を流用、
        算術経路は GBTEMPLATE 0/1/2/3（コンテキスト 16/13/10/10 ビット）+
        AT pixels（template=0 で 4 ペア、それ以外で 1 ペア）+ TPGDON
        （SLTP_CX による行スキップ）を実装。Driver は immediate generic
        region をパースして領域結合演算子（OR/AND/XOR/XNOR/REPLACE）で
        ページに合成する。検証: ユニット 11 増（generic_region 9 +
        mod 2: MMR 経路完走・算術経路完走の往復）
      - セッション 3（2026-06-20、完了）: Symbol dictionary
        （`symbol_dict.rs`）／ Text region（`text_region.rs`）／ Generic
        refinement（`refinement.rs`）／ Huffman B.2–B.15。SDHUFF=0 の
        arithmetic 経路（SDTEMPLATE 0–3、SDREFAGG=1 の単一インスタンス
        refinement 含む）と SBHUFF=0 の text region（refinement・transposed・
        参照コーナー対応）を実装。Generic refinement は GRTEMPLATE 0/1 +
        AT pixels（既定 (-1,-1)）+ TPGRON。Huffman は標準テーブル B.1–B.15
        を pdf.js の Annex B データから移植 + カスタムテーブル（type 53）
        パーサ。Driver は `BTreeMap<u32, SegmentArtifact>` でシンボル列・
        中間ビットマップ・カスタムテーブルを保持し、参照番号で解決する。
        Huffman 経路の symbol/text region は明示的に未対応エラーで返す
        （実 PDF では arithmetic がほぼ全て）。検証: ユニット 49 増
        （huffman 7 + refinement 5 + symbol_dict 5 + text_region 4 +
        mod 3: 空シンボル辞書 / 不正テーブル素通り / 参照無し refinement）
      - セッション 4（2026-06-20、完了）: Pattern dictionary
        （`pattern_dict.rs`）／ Halftone region（`halftone_region.rs`）。
        Pattern dictionary は HDMMR/HDTEMPLATE/HDPW/HDPH/GRAYMAX をパースし、
        全パターンを 1 つの大きな generic region として復号して
        `pattern_width` ごとに分割（AT pixels = T.88 §6.7.5 の固定値）。
        Halftone region は HMMR/HTEMPLATE/HENABLESKIP/HCOMBOP/HDEFPIXEL +
        HGW/HGH/HGX/HGY/HRX/HRY をパースし、算術経路で MSB → LSB の順に
        `HNUMBITPLANES` 個の generic region を 1 本の MQ ストリームから
        復号、Gray code でパターンインデックスを再構成して `>> 8` の
        固定小数点座標で配置する。`SegmentArtifact::Patterns` を追加し、
        Halftone セグメントが referred_segments で参照する。MMR 経路と
        HENABLESKIP は未対応エラー（実 PDF の出現が稀）。検証: ユニット
        17 増（pattern_dict 5 + halftone_region 11 + mod 1: pattern→
        halftone セグメント連鎖の `decode` 完走）
      - セッション 5（2026-07-06、完了）: **描画パスの配線漏れ修正**。
        `decode_stream` は JBIG2 対応済みだったが、`render/image.rs` の
        非対応コーデックのスキップ判定に `JBIG2Decode` が残っており、JBIG2 画像
        XObject / ImageMask が一切描画されていなかった（フィルタ単体の
        ユニットテストのみで、描画までの統合テストが無く発覚が遅れた）。
        スキップ対象を JPX のみに修正し、`tests/jbig2_integration.rs` を
        新設（decode_stream 配線 + XObject 描画 + 保存往復のピクセル検証）。
        **教訓: フィルタ実装の完了条件に「render_page までの統合テスト」を
        含めること**（CCITT は ccitt_integration.rs で担保済みだった）
- [x] progressive JPEG（`filters/dct.rs` の拡張。スキャン文書・写真系で遭遇）
      （2026-06-20 完了）。SOF2 を baseline と同じデコーダ内に統合し、スペクトル
      選択（Ss/Se）と逐次近似（Ah/Al）の複数スキャンを成分ごとの係数バッファ
      （自然順 64/ブロック）に蓄積、全スキャン完了後に一括でデクオンタイズ +
      逆 DCT する（`finalize_progressive`）。DC 初回/精緻化、AC 初回（EOBRUN +
      ZRL）、AC 精緻化（補正ビット + 新規係数配置）を T.81 Annex G.1.2 どおりに
      実装。AC 初回の EOBRUN は現在ブロックを除いた後続数（`(1<<r)-1+付加`）、
      AC 精緻化は現在ブロックを含む数（`(1<<r)+付加`、末尾で 1 減算）という
      非対称性に注意。インターリーブ DC スキャンと非インターリーブ AC スキャン
      （成分自身のブロック格子 = ceil(成分サンプル/8)）、リスタートマーカーに対応。
      12bit・算術符号化は引き続き明示エラー。レンダラは `dct::decode` を呼ぶだけ
      なので画像 XObject / インライン画像から自然に利用される。検証: dct ユニット
      5 増（DC 初回/精緻化・AC EOBRUN off-by-one・係数配置・AC 精緻化補正）+
      統合 7（Pillow で生成した progressive フィクスチャ `prog_*` を 4:4:4/4:2:0・
      奇数サイズで誤差比較）+ 既存の切り詰め/破壊 fuzz に progressive を追加。
      フィクスチャ生成は `tests/fixtures/gen_progressive_jpeg_fixtures.py`
- [x] `/Mask`（ステンシル・カラーキー）（2026-07-06）— `render/image.rs` の
      `decode_image` パスに実装。ストリーム参照は `/ImageMask` 画像として展開し
      （`decode_stencil_bits` を ImageMask 本体と共有）、マスクが「マスクする」を
      示す位置のベースピクセルのアルファを 0 にする。`/Decode [1 0]` で極性反転。
      整数配列はカラーキーマスクとして本体の生サンプル（/Decode 適用前）を再走査し、
      全成分が範囲内のピクセルを透明化。サイズ違いは最近傍リサンプル（`apply_smask`
      と同方式）。`/SMask` 併存時は `/SMask` を優先し `/Mask` は無視。不正な `/Mask`
      （参照先が無い・ImageMask でない・成分数不一致等）は無視して不透明描画。
      検証: image ユニット 7 増（ステンシル抜き・極性反転・リサンプル・カラーキー抜き・
      不正配列無視・SMask 優先・壊れステンシル無視）+ 統合 `tests/mask_integration.rs`
      3（ステンシル／カラーキーの描画ピクセル + 往復一致、壊れマスクの不透明描画）
- [x] ExtGState `/SMask`（ソフトマスク。luminosity/alpha グループ）（2026-07-06）—
      `render/state.rs` の `gs` 演算子で `/SMask` 辞書をパースし、`/G`
      （透明グループ Form）を **gs 実行時点の CTM** でオフスクリーン Pixmap に
      レンダリングして被覆率マスク（`raster::Mask`）を生成、`GraphicsState` の
      `soft_mask` に保持する。以後の塗り・線・テキスト・画像・シェーディング・
      透明グループ合成のすべてで既存クリップとの交差（`effective_clip`）として
      適用する。`/S /Luminosity` は `/BC`（既定黒）を敷いた不透明バッファへ描いて
      輝度（0.3R+0.59G+0.11B）を、`/S /Alpha` は透明バッファのアルファ値を被覆率
      とする。`/TR` は PDF 関数を 256 エントリ LUT 化して適用（`/Identity` は恒等）。
      `/SMask /None` で解除、`q`/`Q` で退避・復元。不正辞書（`/G` 欠落等）は無視。
      簡略化: isolated/knockout は既存の透明グループと同等（isolated 相当）、
      `/TR` 配列は先頭のみ、`/BC` の輝度は成分平均で近似（グループ色空間は見ない）。
      検証: state ユニット 8（Luminosity/Alpha/None 解除/q Q 復元/TR 反転/BC 白/
      不正辞書無視/クリップ交差）+ 統合 `tests/smask_integration.rs` 4
      （Luminosity・Alpha・/None 解除の描画ピクセル + 保存往復一致、不正辞書）
- [ ] シェーディング残り: Type 1（関数ベース）・Type 4–7（メッシュ）・
      uncolored Tiling の正確な色注入（現状は近似）
- [ ] 縦書き（Identity-V。和文ビューワーとしては将来必要）
- [ ] JPXDecode（JPEG 2000。実 PDF での出現は稀。規模大のため最後尾）

**委譲**: 暗号プリミティブ（MD5/SHA/RC4/AES 単体）は **Sonnet 可**
（公式テストベクタで完全検証できる）。セキュリティハンドラ統合・CFF・
透明度は **Opus 推奨**。シェーディング・CCITT は **Opus 可**。

## Phase 7: レンダリング性能・制御 — 規模: 中 ✅ 完了（2026-06-12）

出典: `../PDF_Viewer_rust/MISSING_FEATURES.md` §1・§4・§5。ズーム/パンの全面
再描画と GUI スレッドのブロックが現状の最大の体感問題。Phase 6/8 と独立。

中心は `RenderOptions` の導入（`render_page(index, scale)` は薄いラッパとして維持）:

```rust
pub struct RenderOptions {
    pub scale: f64,                      // 72dpi = 1.0（既定 1.0）
    pub region: Option<[f64; 4]>,        // デバイス px [x, y, w, h]。None = 全面
    pub cancel: Option<Arc<AtomicBool>>, // true で協調キャンセル
    pub annotations: bool,               // 注釈外観の描画（既定 true）
    pub quality: RenderQuality,          // Normal / Fast（サムネイル用）
}
doc.render_page_with(index, &RenderOptions) -> Result<Pixmap>
doc.render_page_into(index, &RenderOptions, &mut Pixmap) -> Result<()>  // バッファ再利用
doc.page_size(index) -> Result<(f64, f64)>  // /Rotate 反映済み論理サイズ（pt）
```

- [x] 領域（タイル）レンダリング: 基底 CTM に `translate(-x, -y)` を合成して
      region サイズの Pixmap に描く。**全面レンダ結果の切り出しとのピクセル一致**で検証
      （矩形・斜め線・ベジェ・テキスト混在ページで最大差 ±1/チャンネル以内を確認。
      整数平行移動でも浮動小数の丸めが変わるため完全一致ではなく ±1 とした）。
      演算列は全件解釈し、範囲外はラスタライザのクリップで落ちる設計。
      演算単位のカリングは効果測定後の追加最適化とする。
      region 指定時はスケールの自動縮小ガードを適用しない（深いズームのタイルが
      目的のため）。タイル自体の大きさには全面と同じ上限ガードをかける
- [x] 協調キャンセル: `Renderer` の演算ループ 16 件ごと + グリフ単位 +
      画像デコード・描画の行単位にチェックを挿入。`PdfError::Cancelled` を追加し、
      部分結果は返さず `Err`
- [x] `render_page_into`: 既存 `Pixmap` の再利用（`Pixmap::reset` を追加。
      サイズ不一致は内部で作り直し）
- [x] 注釈描画の ON/OFF（`annotations: false` で /AP をスキップ）
- [x] `quality: Fast`: AA の縦サブスキャン 4x→1x（`fill_path_aa` を追加）・
      画像補間を最近傍に切替（サムネイル・先読み用。画質劣化は許容）
- [x] `page_size(index)`（/Rotate 反映済み論理サイズ）。DPI 換算は
      `scale = dpi / 72.0` の指針を rustdoc に明記（換算ヘルパ関数は増やさない）

検証済み: 統合テスト 7（タイル=全面切り出し一致・ページ外白・不正 region 拒否・
キャンセル・into 再利用一致・注釈 OFF・Fast 品質・page_size 回転整合）。
既存テストは全て無変更でパス（既定動作の互換を維持）（2026-06-12）。

実績: 委譲なしで直接実装（1 セッション、全 6 項目 + ドキュメント同期）。

## Phase 8: テキスト検索・選択 API — 規模: 中 ✅ 完了（2026-06-12、選択支援ヘルパは 2026-07-07 追加）

出典: `../PDF_Viewer_rust/MISSING_FEATURES.md` §2。ビューワーの Ctrl+F と
テキスト選択（キャレット・ドラッグ）に必要。Phase 7 と独立・並行可能。

- [x] グリフ単位ボックス: `TextSpan` に `glyphs: Vec<SpanGlyph { text, bbox }>` を追加
      （スパン状態機械のコードごとの advance 区間を記録して bbox 化。
      `glyphs[].text` の連結 = `span.text` の不変条件をテストで保証。
      既存フィールドは不変 = ビューワー側の読み取り互換を維持）
- [x] 検索 API:
      `doc.search_page(index, query, &SearchOptions) -> Vec<SearchHit { rects }>` と
      全ページ版 `doc.search(query, ..) -> Vec<(usize, SearchHit)>`。
      `SearchOptions { case_insensitive: bool }`（正規表現はスコープ外）。
      新モジュール `search.rs`。ヒット同士は重ねない（Ctrl+F 挙動）
- [x] スパン跨ぎマッチ: 同一行判定（bbox 縦中心差が実効サイズの 0.5 倍以内。
      ベースラインはスパンに保持していないため中心で代用）で隣接スパンを連結し、
      行を跨ぐ境界と同一行の大きな隙間（0.3 em 超。Chromium 系の
      「1 グリフ 1 Tj」対応）に空白 1 個を仮定して照合。クエリ側の空白類も
      空白 1 個に正規化。ヒットの矩形は行ごとにマージして `rects` に分割する
- [x] （選択支援）`SearchHit`/グリフボックスだけで足りるかビューワー側で検証し、
      必要ならヒットテストヘルパ `span/glyph_at(point)` を追加（2026-07-07 完了。
      検証結果: ビューワーはユーザー空間↔デバイスの座標変換（回転込み）を
      既に持つため座標系は既存規約で足りるが、行スナップ付きヒットテストと
      「範囲 → 選択テキスト + 行マージ矩形」は検索と同じ行ヒューリスティックの
      重複実装になるため**ヘルパ要**と判断。新モジュール `selection.rs` に
      `span_at`/`glyph_at`（厳密ヒット）、`nearest_glyph`（縦→横の 2 段階
      距離でスナップ。行末より右は同じ行の末尾に吸着）、`select_range`
      （両端含む・順序自動正規化。`Selection { text, rects }`。text は
      隙間→空白/行境界→改行で復元、rects は行ごとにマージ）を追加。
      行判定は `search.rs` と pub(crate) 共有。関数は `&[TextSpan]` を
      受け取る形（マウス移動ごとの呼び出しを想定し、スパン抽出は
      ビューワー側でキャッシュする）。ビューワー側のドラッグ選択 UI・
      クリップボード連携は `../PDF_Viewer_rust` 側の作業として残る）

検証済み: search ユニット 8（矩形位置・大小文字・スパン/行跨ぎ・隙間空白・
非重複・空クエリ・上付きの同一行扱い）+ 統合 6（往復検索・case_insensitive・
行跨ぎ 2 矩形・全ページ・グリフ連結/単調性/境界箱整合・cm スケール追従）
（2026-06-12）。選択支援: selection ユニット 9（厳密ヒット/境界/スナップ・
行末吸着・範囲選択のテキスト/矩形・逆順正規化・範囲外 clamp・空入力）+
統合 3（往復ヒットテスト全グリフ・行跨ぎ選択と検索矩形の一致・cm スケール
追従）（2026-07-07）。

実績: 委譲なしで直接実装（Phase 7 と同一セッション、ドキュメント同期込み。
選択支援ヘルパは 2026-07-07 に別セッションで追加）。

---

## 推奨経路

~~最短で「動くビューワー」: Phase 1 → 2 → 5~~ → **達成済み**（Phase 1–5 完了。
ビューワーは `../PDF_Viewer_rust` で稼働中）。Phase 7・8 も完了。
Phase 6 の当初優先列（CFF → 暗号化 → シェーディング → 透明度 → CCITT →
JBIG2 → progressive JPEG）も完了。Type3 フォントも対応済み（2026-07-06）。

残タスクの推奨順（2026-07-06 更新）:

1. ~~**ExtGState `/SMask`**（Phase 6 残）~~ → **完了**（2026-07-06。画像 `/Mask`
   （ステンシル・カラーキー）と同日に実装。上記チェック参照）
2. ~~**Type3 フォント**（Phase 6 残）~~ → **完了**（2026-07-06。TeX 系
   （古い dvips 出力）で遭遇。CharProc を Form XObject の `Do` 再帰機構で
   実行。上記 Phase 6 チェック参照）
3. ~~**Phase 8 の選択支援検証**~~ → **完了**（2026-07-07。ヘルパ要と判断し、
   `selection.rs`（`span_at`/`glyph_at`/`nearest_glyph`/`select_range`）を
   追加。上記 Phase 8 チェック参照。ビューワー側のドラッグ選択 UI・
   クリップボード連携は `../PDF_Viewer_rust` 側の作業）
4. **シェーディング Type 4–7（メッシュ）・Type 1（関数ベース）** — 遭遇したら
5. **縦書き（Identity-V）・JPX** — 事例が出るまで保留

いずれも「手元の実 PDF が表示できない」事例ドリブンで優先度を入れ替えてよい。

## コード健全性監査（2026-07-06）

プランとコードの突き合わせ時に実施した監査の結果。

- **修正済み**: ① JBIG2 描画パスの配線漏れ（Phase 6 セッション 5 参照）。
  ② `render/image.rs` モジュールドキュメントの陳腐化（JBIG2 / progressive
  JPEG を「非対応」と記載したまま）。③ `render/colorspace.rs`
  `default_decode` の陳腐化した `#[allow(dead_code)]`（実際は使用中）。
  ④ clippy `collapsible_match` 1 件（`function.rs` の `Ps4Value::as_number`）。
- **意図的に残す dead_code**（コメントで理由説明済み・容認）:
  `cff.rs` の `charset`（間接利用）、`truetype.rs` の `index_to_loc_format`
  （解析済みフィールドの保持）、`filters/jbig2/mod.rs` の
  `SegmentArtifact::Table`（カスタム Huffman テーブルは組み立てるが、
  Huffman 経路の symbol/text region が未対応のため現状未消費。
  Huffman 経路対応時に使われる）。
- **その場凌ぎの回避策は検出されず**: 「未対応 → 読み飛ばし/明示エラーへの
  縮退」はいずれも仕様（耐故障性）として設計・文書化されており、TODO/FIXME/
  HACK マーカーもゼロ。DCT の progressive スキャンでのハフマンテーブル
  クローンはスキャン単位（MCU 単位ではない）でコストは無視できる。
