# ClipDeck 設計・要件仕様書

## 1. 目的

Ubuntu 24.04（GNOME Shell 46 / Wayland）上で、Windows 11 の `Win + V` クリップボード履歴と同等以上の操作性を備え、他ディストリビューション（wlroots 系 Wayland コンポジタ、KDE Plasma、X11 環境）でも動作するネイティブのクリップボード履歴アプリケーションを構築する。

---

## 2. 言語・技術選定の比較と決定

| 候補 | 実行速度 | 常駐メモリ（RSS） | ビルド速度（クリーン / 差分） | 日本語・絵文字・IME | 判定 |
|---|---|---|---|---|---|
| **Rust + `winit` + `softbuffer` + `tiny-skia` + `cosmic-text` + `rusqlite`** | 非常に高速（GC 停止なし、描画 < 2ms） | 極めて低い（デーモン < 15MB、UI < 35MB、Mesa GL/Vulkan コンテキスト不要） | 約 30秒 / **約 1.5〜3秒** | `fontdb`/`fontconfig` による `Noto Sans CJK JP` + `Noto Color Emoji` フルカラー描画、`zwp_text_input_v3` で `fcitx5` 対応 | **採用** |
| Rust + `iced` (`wgpu`) | 高速 | 中〜高（wgpu/Mesa で 60〜100MB） | 約 100秒 / 約 6〜12秒 | `iced` 0.13 の Wayland IME 未成熟 | 不採用 |
| Go + Gio / Fyne | 高速 | 中（25〜45MB） | 約 5秒 / 約 1秒 | CJK フォールバック、カラー絵文字、`fcitx5` IME が弱い | 不採用 |
| C++ + Qt6 / GTK4 | 高速 | 中（30〜60MB） | 中〜遅い | 優秀 | 追加 `-dev` パッケージ必須かつ実装コスト高のため不採用 |

### 選定理由

Ubuntu 24.04 標準の `wayland-client` / `xkbcommon` / `x11` と Cargo クレート（`rusqlite` bundled）のみで完結するため、追加のシステムパッケージが不要でビルド環境の再現性が高い。

常駐ポップアップで Mesa OpenGL/Vulkan コンテキストを保持すると 50〜90MB の RSS を消費する。`tiny-skia` + `softbuffer` による CPU SHM レンダリングと差分・イベント駆動描画により、既定サイズの 420×580px（2x HiDPI で 840×1160px）でも 1〜3ms で描画しつつ低メモリを維持する。

Workspace を 4 クレート（`core` / `platform` / `ui` / `bin`）に分割して `[profile.dev.package."*"] opt-level = 2` を設定し、依存クレートの実行速度を保ちながら自前コードの差分ビルドを数秒に抑える。

---

## 3. Windows 11 `Win + V` 動作要件と超過要件

### 3.1 Windows 11 `Win + V` 完全互換要件

#### 1. どこからでもキーボードで呼び出し（`Super + V`）

任意の入力欄、ブラウザ、エディタ、端末、フルスクリーンアプリ上から `Super + V` で即座にポップアップを表示する。表示中に `Super + V`、`Esc`、または外部クリック（フォーカス喪失）で即座に閉じ、元のウィンドウへフォーカスを戻す。Ubuntu 既定では `org.gnome.shell.keybindings toggle-message-tray` が `['<Super>v', '<Super>m']` に割り当てられているため、導入スクリプトで `<Super>m` を残したまま `<Super>v` を解放し、アンインストール時に復元する。

#### 2. カーソル・アクティブウィンドウ付近へのスマート配置とドラッグ移動

ポインタ位置とアクティブモニタのワークエリアを取得し、画面外やパネル・ドックに重ならないようクランプして配置する。HiDPI（2.0x 含む）座標も正確に扱う。表示後はウィンドウ上部のドラッグハンドルや、ヘッダー・フッターのボタン以外の空き領域をマウスでドラッグして位置を移動できる。

#### 3. 選択・クリックによる即時自動貼り付け

カードのクリック、または `↑` / `↓` + `Enter`（さらに `Alt + 1`〜`9`）で次の手順を自動実行する。

1. 選択項目（HTML + プレーンテキスト、PNG 画像、URI 等）をシステムクリップボードへ書き込む。自己書き込みトークンにより重複記録を抑止し、表示順位はコピー時の時系列順を維持したまま使用回数のみ更新する。
2. ポップアップを非表示にする。
3. 直前にフォーカスされていたウィンドウをアクティブ化する。
4. 修飾キーの残留を回避した上で、`Ctrl + V` を仮想キーボードから送信する。対象ウィンドウが端末エミュレータ（既定の端末および設定の `extra_terminals`）の場合は、自動的に `Ctrl + Shift + V` を送信する。

#### 4. 書式なし貼り付け（Paste as plain text）

`Shift + Enter` またはカードアクションにより、HTML 書式を除いたプレーンテキストのみを貼り付ける。

#### 5. ピン留め・削除・一括削除

`Ctrl + P` またはピンボタンでピン留めと解除を切り替える。ピン留め項目は再起動や一括削除後も保持され、件数上限による自動削除の対象外とする。`Delete` またはゴミ箱ボタンで個別削除し、ヘッダーの一括削除ボタン（「未ピンを削除」）でピン留め以外の履歴を一括削除する。

#### 6. 表現パネル統合（絵文字・顔文字・記号タブ）

Windows 11 の `Win + V` / `Win + .` 統合パネルに相当するタブ切替（履歴 / ピン / 絵文字 / 顔文字 / 記号）を備え、選択すると即座に自動貼り付けする。絵文字は `Noto Color Emoji` のフルカラービットマップで描画し、日本語・英語キーワードで検索できる。

### 3.2 Windows 11 を上回る独自要件

#### 1. 大容量・高速検索（FTS5 + インクリメンタル絞り込み）

Windows 11 の 25 件制限をなくし、既定 500 件（`10〜5000` 件で設定変更可能）の通常履歴と無制限のピン留め項目を SQLite（WAL + FTS5）で永続化する。ポップアップを開いた直後から文字を打つだけで即座にフィルタリングでき、`↑` / `↓` / `Enter` / `Esc` によるキーボード操作もモード切替なしで併用できる。`fcitx5` による日本語 IME 入力（`Preedit` 表示・確定）にも対応する。

#### 2. コンテンツ種別の自動判定とリッチカード表示

クリップボードの内容に応じてカードの表示形式を切り替える。

- カラーコード（`#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb(...)`, `hsl(...)`）: 実色スウォッチチップを表示する。
- URL: ドメインバッジとリンクアイコンを表示する。
- コード断片: 等幅フォント（`Moralerspace` / `DejaVu Sans Mono` 等）と専用背景で視認性を高める。
- 画像: バックグラウンド生成済みの角丸サムネイル、解像度（例: `1920×1080`）、容量を表示する。
- ファイル URI: ファイル名一覧と件数バッジを表示する。
- コピー元アプリ名と相対時刻: `Firefox · 2分前` のようにメタ情報を表示する。

#### 3. 数字キーによる一発貼り付け

表示上位 9 件に `1`〜`9` バッジを表示し、`Alt + 1`〜`Alt + 9` で即座に貼り付ける。

#### 4. プライバシー保護

`x-kde-passwordManagerHint` が `secret` のコピーや、パスワードマネージャ（`keepassxc`, `bitwarden`, `1password`, `seahorse` 等）および設定で除外指定されたアプリ（`excluded_apps`）からのコピーを自動除外する。ヘッダーのトグルで履歴記録を一時停止することもできる。

#### 5. テキスト変換アクション

カードのアクションボタン、ショートカット、または CLI（`clipdeck paste`）で「書式なしで貼り付け」「前後空白・改行を整形して貼り付け（`--trim`）」「コピーのみ（`Ctrl + C` / `--copy-only`）」を提供する。

#### 6. GUI 設定画面と即時反映

ヘッダー右端の設定ボタン、コマンド `clipdeck settings`、またはアプリ一覧の `ClipDeck` から設定画面を開ける。GUI 上でテーマ（システム / ライト / ダーク）、ウィンドウサイズ（幅 `360〜720px` / 高さ `420〜900px`）、最大保存件数（`10〜5000` 件）、最大サイズ（`1〜256 MiB`）、画像の保存、起動時の一時停止、起動時の未ピン削除、除外アプリ、端末アプリの変更と、既定値へのリセットを行える。変更内容は即座に `$XDG_CONFIG_HOME/clipdeck/config.toml` へ保存され、動作中のデーモンと画面（テーマ、ウィンドウサイズ、履歴保持上限など）にもすぐ反映される。

#### 7. アプリアイコンとデスクトップ統合

`scripts/install.sh` は `assets/icons/` にある `hicolor` テーマ用アイコン（SVG および 48 / 64 / 128 / 256 / 512px の PNG）と `assets/clipdeck.desktop` を `$XDG_DATA_HOME` 配下へ配置し、アイコンキャッシュとデスクトップデータベースを更新する。アプリ一覧の `ClipDeck` は設定画面（`clipdeck settings`）を起動し、デスクトップアクションとして履歴ウィンドウを開く操作（`clipdeck toggle`）を提供する。`scripts/uninstall.sh` はこれらを削除し、キャッシュを再更新する。

---

## 4. アーキテクチャ設計（マルチバックエンド & 低オーバーヘッド）

```text
+-----------------------------------------------------------------------+
|  Platform Bridge Layer                                                |
|  [GNOME Shell 45-48 Extension]  |  [wlroots/KDE]  |  [X11 XFixes/XTest]|
+--------------------+--------------------+-----------------+-----------+
                     | Unix Domain Socket ($XDG_RUNTIME_DIR/clipdeck.sock)
                     v
+-----------------------------------------------------------------------+
|  clipdeck daemon (単一常駐プロセス / 常時 < 15MB RSS / Idle 0% CPU)    |
|  - clipdeck-core: SQLite WAL+FTS5, BLAKE3 重複排除, Blob & サムネイル  |
|  - clipdeck-platform: 自動バックエンド検出 & 抽象化トレイト             |
|  - clipdeck-ui: 常駐・待機型ポップアップ (表示時 < 35MB / 非表示時解放) |
+-----------------------------------------------------------------------+
```

### 4.1 GNOME Shell Wayland ブリッジ拡張（`gnome-extension/`）

GNOME Shell 45〜48（Wayland）は `wlr-data-control-v1` / `wlr-layer-shell` / `virtual-keyboard-v1` を公開しないため、コンポジタ特権が必要な最小限の操作のみを薄い GNOME Shell 拡張（`clipdeck@digitalsp.github.io`）が担当する。UI ロジックや履歴保持は拡張に持たせない。

1. クリップボード監視: `global.display.get_selection()` の `owner-changed` シグナル（ポーリングゼロ）を購読し、直近アクティブウィンドウの `wm_class`・タイトル・MIME タイプ一覧（`x-kde-passwordManagerHint` 検査含む）を取得し、テキスト／HTML／画像バイト列を Unix ソケット経由で `clipdeck` デーモンへ送信する。
2. グローバルショートカット: `Main.wm.addKeybinding` で `<Super>v` を登録し、押下時にポインタ座標 `(px, py)`、アクティブモニタのワークエリア、直前フォーカスウィンドウ参照を保存した上でデーモンへ `TogglePopup` メッセージを送信する。
3. ウィンドウ配置と最前面化: `global.display` の `window-created` で `clipdeck` ポップアップウィンドウ（`wm_class` / `app_id = "clipdeck"`）を検出し、`make_above()`、`stick()`、およびワークエリア内にクランプした `move_frame(false, x, y)` を適用する。
4. クリップボード書き込み・フォーカス復元・自動貼り付け: デーモンから `PasteCommand { mime_type, data_base64, plain_text_base64, use_terminal_paste }` を受信すると、自己書き込みフラグを立てて `St.Clipboard` / `Meta.Selection` にコンテンツを設定し、保存しておいた直前フォーカスウィンドウへ `activate(global.get_current_time())` でフォーカスを戻す。フォーカス復帰と物理修飾キー（`Super` 等）の解放を確認したあと（最小遅延 25ms）、`Clutter.get_default_backend().get_default_seat().create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE)` を用いて `Control_L` +（端末なら `Shift_L` +）`v` を `notify_keyval` で送出する。

### 4.2 他 Linux ディストリビューション向けバックエンド（`clipdeck-platform`）

起動時に `XDG_CURRENT_DESKTOP`、`WAYLAND_DISPLAY`、`DISPLAY` から最適バックエンドを自動選択する。

1. `GnomeBridgeBackend`: GNOME Wayland 環境でブリッジ拡張と Unix ソケット連携する。
2. `WlrootsBackend`: Hyprland / Sway / Niri / River / Wayfire / Labwc / KDE Plasma 6 等の `zwlr_data_control_manager_v1` 対応環境で、`wl-paste` / `zwlr-data-control` 監視および `wtype` / `ydotool` による自動貼り付けを行う。
3. `X11Backend`: `x11rb` による `XFixes` イベント駆動監視、`XGrabKey` による `Super+V`、`XTest` による `Ctrl+V` / `Ctrl+Shift+V` 送出、EWMH によるウィンドウ位置制御・フォーカス復元を行う。

---

## 5. パフォーマンス・最適化基準（厳守項目）

### 1. 完全イベント駆動（Idle CPU 0%）

ポーリングタイマーによるクリップボード監視を禁止する。UI イベントループは待機時 `ControlFlow::Wait` を厳守し、アニメーション進行中のみフレームレートに同期して再描画し、アニメーション完了と同時に即時 `ControlFlow::Wait` へ戻す。

### 2. 厳格なメモリ管理

64KB を超える画像・大容量ペイロードは SQLite 本文に入れず、BLAKE3 ハッシュ名で `$XDG_DATA_HOME/clipdeck/blobs/` に保存する。画像サムネイル（最大 360×160px）は保存時にバックグラウンドスレッドで事前生成し、UI はデコード済みサムネイルを上限付き LRU キャッシュ（最大 32 件）で保持する。ウィンドウ非表示時は `tiny-skia::Pixmap` 等の大画面ピクセルバッファを解放し、常駐メモリを最小化する。

### 3. 描画パイプラインの最適化

ビューポートに表示されるカード（前後 1 件のバッファ含む）のみをレイアウト・描画するリスト仮想化を行う。テキストレイアウトは `cosmic_text::Buffer` を `(item_id, layout_width, font_kind)` でキャッシュしてスクロール・ホバーごとの再シェーピングを防ぎ、`SwashCache` もフレームを跨いで再利用する。DB クエリ・画像デコード・IPC I/O で描画スレッドをブロックしない。

### 4. 視覚デザインと UI 品質

GNOME の `color-scheme`（`prefer-dark` / `default`）への追従（`system`）または `light` / `dark` を選べるモダンなテーマを備え、HiDPI（`scale_factor = 2.0` 等）で物理ピクセル単位に鮮明な描画を行う。日本語 UI 文言は自然で簡潔な表現とし、不要な説明文やアイブロウラベルを置かない。

---

## 6. キーボードショートカット一覧

| キー | 動作 |
|---|---|
| `Super + V` | ポップアップの表示／非表示切替 |
| `↑` / `↓` / `Ctrl + J` / `Ctrl + K` | 項目選択の上下移動（表現タブでは `←` / `→` で左右移動） |
| `Enter` | 選択項目を元の入力欄へ即時自動貼り付け |
| `Shift + Enter` | 書式を除去してプレーンテキストで自動貼り付け |
| `Ctrl + C` | 貼り付けずにクリップボードへコピーのみ |
| `Alt + 1` 〜 `Alt + 9` | 表示上位 1〜9 番目を即時自動貼り付け |
| `Ctrl + P` | 選択項目のピン留め／解除 |
| `Delete` | 選択項目を削除 |
| `Ctrl + Tab` / `Ctrl + Shift + Tab` | タブ切替（履歴 / ピン / 絵文字 / 顔文字 / 記号） |
| `Tab` | 履歴タブ内の種別フィルタ切替（すべて / テキスト / 画像 / リンク・コード） |
| 文字入力 | 即座に検索フィルタへ反映（`fcitx5` 日本語 IME 対応） |
| `Backspace` | 検索文字を削除 |
| `Esc` | 検索文字を消去し、空ならポップアップを閉じて元ウィンドウへ復帰（設定画面では入力解除または履歴画面へ戻る） |
