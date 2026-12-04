# ClipDeck

ClipDeck は Linux デスクトップ用のクリップボード履歴です。テキスト、HTML、画像、ファイルの URI を保存します。Super + V で履歴を開き、項目をクリックすると、直前のウィンドウに貼り付けます。絵文字、顔文字、記号も同じ画面から入力できます。

## インストール

Ubuntu 24.04 の GNOME Wayland セッションで、Rust の stable ツールチェーン、C コンパイラ、Python 3 と PyGObject、GLib のスキーマコンパイラが使える状態で実行します。日本語とカラー絵文字の表示には Noto Sans CJK JP と Noto Color Emoji を使います。

```sh
./scripts/install.sh
~/.local/bin/clipdeck doctor
```

スクリプトはバイナリ、GNOME Shell 拡張、systemd のユーザーサービスを配置します。通知を開くショートカットから Super + V だけを外し、元の設定を保存します。Wayland 環境で初めて拡張を導入した場合は、一度再ログインすると拡張が自動で有効になります。

X11 では ClipDeck が Super + V を登録します。wlroots 系や KDE Wayland では、コンポジタがクリップボードの監視に対応している必要があります。wl-clipboard と貼り付け用のツールを導入し、デスクトップのショートカットに `~/.local/bin/clipdeck toggle` を登録してください。`clipdeck doctor` でツールの検出結果を確認できます。

## 操作

| キー | 操作 |
|---|---|
| Super + V | 履歴を開閉します。 |
| 文字入力 | 履歴または表現を検索します。 |
| ↑ / ↓、Ctrl + K / J | 選択項目を移動します。表現タブでは ← / → で同じ行を移動できます。 |
| Enter、Alt + 1〜9 | 選択項目、または番号に対応する項目を貼り付けます。 |
| Shift + Enter、Ctrl + C | それぞれ書式なしで貼り付けるか、コピーだけを行います。 |
| Ctrl + P、Delete | それぞれピン留めを切り替えるか、選択項目を削除します。 |
| Ctrl + Tab、Ctrl + Shift + Tab | 次または前のタブに移動します。 |
| Tab | 履歴の種別フィルタを切り替えます。 |
| Esc | 検索文字列を消します。空のときは履歴を閉じます。 |

ヘッダーの一時停止ボタンで履歴の記録を止められます。一括削除ではピン留めした項目が残ります。

## コマンド

```sh
clipdeck list --query Rust --limit 10
clipdeck list --pinned
clipdeck paste 42 --plain
clipdeck paste 42 --trim --copy-only
clipdeck clear
clipdeck pause
clipdeck resume
clipdeck status
clipdeck render-demo /tmp/clipdeck.png
```

`clipdeck daemon --headless` は UI を起動せずに IPC を受け付けます。サービスのログは `journalctl --user -u clipdeck.service` で確認できます。

## 設定とアンインストール

設定ファイルは `${XDG_CONFIG_HOME:-~/.config}/clipdeck/config.toml` です。既定では未ピンの履歴を 500 件まで保存します。次の例は起動時に未ピンの履歴を削除し、指定したアプリからのコピーを除外します。設定を変更したら `systemctl --user restart clipdeck.service` で反映します。

```toml
clear_unpinned_on_boot = true
excluded_apps = ["org.example.PrivateEditor"]
```

`./scripts/uninstall.sh` でサービス、拡張、バイナリを削除し、通知のショートカットを復元します。履歴は `${XDG_DATA_HOME:-~/.local/share}/clipdeck` に残ります。ピン留めした項目を含む全ての履歴と設定も削除するには、`./scripts/uninstall.sh --purge` を実行してください。
