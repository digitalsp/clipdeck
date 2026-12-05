# ClipDeck

<img src="assets/icons/clipdeck.svg" width="64" alt="ClipDeck アイコン">

ClipDeck は Linux デスクトップ向けのクリップボード履歴アプリです。テキスト、HTML、画像、ファイルの URI を保存します。`Super + V` で履歴を開いて項目をクリックすると直前のウィンドウへ貼り付けられ、同じ画面から絵文字、顔文字、記号も入力できます。

## インストール

Ubuntu 24.04 の GNOME Wayland セッション上で、Rust の stable ツールチェーン、C コンパイラ、Python 3、PyGObject、GLib のスキーマコンパイラが利用できる環境で実行します。日本語とカラー絵文字の表示には Noto Sans CJK JP と Noto Color Emoji を使用します。

```sh
./scripts/install.sh
~/.local/bin/clipdeck doctor
```

インストールスクリプトはバイナリ、hicolor テーマ用のアプリアイコン（SVG および各サイズ PNG）、デスクトップエントリ（`clipdeck.desktop`）、GNOME Shell 拡張、systemd のユーザーサービスを配置し、通知トレイを開くショートカットから `Super + V` だけを外して元の設定を保存します。Wayland 環境で初めて拡張を導入した場合は、一度再ログインすると拡張が自動で有効になります。

X11 環境では ClipDeck 本体が `Super + V` を登録します。wlroots 系や KDE Wayland 環境では、コンポジタがクリップボードの監視に対応している必要があります。wl-clipboard と貼り付け用ツール（wtype または ydotool）を導入したうえで、デスクトップのショートカットに `~/.local/bin/clipdeck toggle` を登録してください。ツールの検出結果は `clipdeck doctor` で確認できます。

## 操作

| キー | 操作 |
|---|---|
| `Super + V` | 履歴ウィンドウを開閉します。 |
| 文字入力 | 履歴や表現を検索します。 |
| `↑` / `↓`、`Ctrl + K` / `J` | 選択項目を上下に移動します。表現タブでは `←` / `→` で同じ行を左右に移動できます。 |
| `Enter`、`Alt + 1〜9` | 選択項目、または番号に対応する項目を貼り付けます。 |
| `Shift + Enter` | 書式を除いたプレーンテキストとして貼り付けます。 |
| `Ctrl + C` | 貼り付けずにクリップボードへコピーします。 |
| `Ctrl + P` | 選択項目のピン留めを切り替えます。 |
| `Delete` | 選択項目を削除します。 |
| `Ctrl + Tab`、`Ctrl + Shift + Tab` | 次または前のタブへ移動します。 |
| `Tab` | 履歴タブ内の種別フィルタを切り替えます。 |
| `Esc` | 検索文字列を消去します。検索欄が空のときはウィンドウを閉じます。 |

ウィンドウ上部のドラッグハンドルや、ヘッダーとフッターのボタン以外の空き領域をマウスでドラッグすると、ウィンドウを移動できます。ヘッダーの一時停止ボタンで履歴の記録を止められ、一括削除を実行してもピン留めした項目は残ります。

## コマンド

```sh
clipdeck list --query Rust --limit 10
clipdeck list --pinned
clipdeck paste 42 --plain
clipdeck paste 42 --trim --copy-only
clipdeck settings
clipdeck clear
clipdeck pause
clipdeck resume
clipdeck status
clipdeck render-demo /tmp/clipdeck.png
```

`clipdeck daemon --headless` は UI を起動せずに IPC を受け付けます。サービスのログは `journalctl --user -u clipdeck.service` で確認できます。

## 設定とアンインストール

ヘッダー右端の設定ボタン、コマンド `clipdeck settings`、またはアプリ一覧の `ClipDeck` から設定画面を開くと、テーマ、ウィンドウサイズ（幅と高さ）、最大保存件数、最大サイズ、画像の保存、起動時の一時停止、起動時の未ピン削除、除外アプリ、端末アプリを変更でき、既定値へも戻せます。変更内容は即座に `${XDG_CONFIG_HOME:-~/.config}/clipdeck/config.toml` へ保存され、動作中の画面にもすぐ反映されます。

設定ファイルをテキストエディタで直接編集した場合は、`systemctl --user restart clipdeck.service` で反映します。既定では未ピンの履歴を 500 件まで保存します。次の例は起動時に未ピンの履歴を削除し、指定したアプリからのコピーを除外する設定です。

```toml
clear_unpinned_on_boot = true
excluded_apps = ["org.example.PrivateEditor"]
```

`./scripts/uninstall.sh` を実行すると、サービス、拡張機能、バイナリ、アプリアイコン（`hicolor` 内の SVG と各サイズ PNG）、`clipdeck.desktop` を削除し、通知トレイのショートカットを復元します。履歴は `${XDG_DATA_HOME:-~/.local/share}/clipdeck` に残ります。ピン留めした項目を含む全ての履歴と設定も削除する場合は、`./scripts/uninstall.sh --purge` を実行してください。
