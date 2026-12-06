# ClipDeck

<img src="assets/icons/clipdeck.svg" width="64" alt="ClipDeck アイコン">

ClipDeck は Linux デスクトップ向けのクリップボード履歴アプリです。テキスト、HTML、画像、ファイルの URI を保存します。`Super + V` で履歴を開いて項目をクリックすると直前のウィンドウへ貼り付けられ、同じ画面から絵文字、顔文字、記号も入力できます。

## インストール

[GitHub Releases](https://github.com/digitalsp/clipdeck/releases) からお使いのディストリビューション向けパッケージ（`.deb` / `.rpm` / `.pkg.tar.zst`）をダウンロードしてインストールします。

**Ubuntu / Debian (`.deb`)**

```sh
sudo apt install ./clipdeck_*_amd64.deb
```

**Fedora / RHEL / openSUSE (`.rpm`)**

```sh
sudo dnf install ./clipdeck-*.x86_64.rpm
```

**Arch Linux / Manjaro（AUR または `.pkg.tar.zst`）**

```sh
# AUR（公開後）
yay -S clipdeck-bin   # ビルド済みバイナリ
yay -S clipdeck       # ソースからビルド

# GitHub Releases のパッケージから直接導入する場合
sudo pacman -U ./clipdeck-*-x86_64.pkg.tar.zst
```

インストール後、ユーザーサービスを有効化します。

```sh
systemctl --user daemon-reload
systemctl --user enable --now clipdeck.service
clipdeck doctor
```

GNOME Wayland 環境では、同梱の GNOME Shell 拡張を有効化してください（初回導入後は一度再ログインが必要です）。通知トレイの `Super + V` と競合する場合は、GNOME の「設定 → キーボード → ショートカット」から通知一覧のショートカットを変更してください。

```sh
gnome-extensions enable clipdeck@digitalsp.github.io
```

X11 環境では ClipDeck 本体が `Super + V` を登録します。wlroots 系や KDE Wayland 環境では、コンポジタがクリップボードの監視に対応している必要があります。wl-clipboard と貼り付け用ツール（wtype または ydotool）を導入したうえで、デスクトップのショートカットに `clipdeck toggle` を登録してください。ツールの検出結果は `clipdeck doctor` で確認できます。

日本語とカラー絵文字の表示には Noto Sans CJK JP と Noto Color Emoji を使用します。ソースからローカルビルドして試す場合は、開発用スクリプト `./scripts/install.sh` も利用できます。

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
# 機密候補（秘密鍵・APIキー等）の扱い: "ephemeral"（既定・メモリ内一時保持） / "ignore" / "allow"
sensitive_policy = "ephemeral"
sensitive_ttl_secs = 120
# 一括削除時に SQLite WAL をトランケートするか（既定 true）
wal_checkpoint_on_clear = true
# 外部 CLI（clipdeck list / paste 等）からの履歴参照を許可するか（他プロセスからの窃取防止のため既定 false）
allow_cli_read = false
```

`./scripts/uninstall.sh` を実行すると、サービス、拡張機能、バイナリ、アプリアイコン（`hicolor` 内の SVG と各サイズ PNG）、`clipdeck.desktop` を削除し、通知トレイのショートカットを復元します。履歴は `${XDG_DATA_HOME:-~/.local/share}/clipdeck` に残ります。ピン留めした項目を含む全ての履歴と設定も削除する場合は、`./scripts/uninstall.sh --purge` を実行してください。

## ライセンス

ClipDeck は [MIT License](LICENSE) のもとで提供されます。

- **GNOME Shell 拡張について**: 同梱の GNOME Shell 拡張（`gnome-extension/clipdeck@digitalsp.github.io/`）も MIT ライセンスで提供しており、GNOME Shell の `GPL-2.0-or-later` と互換性を保っています。
- **生成AIの利用と権利表記について**: 本プロジェクトのソースコードおよびドキュメントの作成には生成AIによる支援が含まれています。著作権が成立する範囲については MIT ライセンスのもとで許諾し、AI生成により著作権が成立しない部分についても同様に無保証（AS IS）かつ自由に利用できるものとします。万一、第三者の権利を侵害するおそれのある箇所にお気づきの場合は、GitHub Issues にてご連絡いただければ速やかに対応します。
