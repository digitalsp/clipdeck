# セキュリティポリシー

## 脆弱性の報告方法

ClipDeck に関するセキュリティ上の脆弱性（パスワードマネージャ除外の回避、IPC ソケット権限や認証の不備、クリップボードデータの意図しない漏洩、GNOME Shell 拡張の入力検証不備など）を発見した場合は、**公開 Issue や Pull Request には投稿せず**、GitHub の [Private Vulnerability Reporting](https://github.com/digitalsp/clipdeck/security/advisories/new) から非公開でご報告ください。

報告の際は、可能な範囲で以下の情報を含めていただけると調査がスムーズです。

- 影響を受けるコンポーネント（デーモン / UI / GNOME Shell 拡張 / スクリプト等）とバージョン（またはコミットハッシュ）
- 再現手順と環境情報（ディストリビューション、Wayland / X11、コンポジタ等）
- 想定される影響範囲と、あれば修正案

## セキュリティ設計の前提

- ClipDeck はローカルの単一ユーザーセッション内で動作することを前提としており、ネットワーク通信を行いません（systemd ユニットでも `RestrictAddressFamilies=AF_UNIX` を設定しています）。
- デーモン起動時に `PR_SET_DUMPABLE = 0`・`PR_SET_NO_NEW_PRIVS = 1`（および systemd の `LimitCORE=0`）を設定し、コアダンプや他プロセスからの `ptrace`・`/proc/<pid>/mem` 参照によるメモリ内データ漏洩を防止します。
- IPC ソケットは所有者専用の `0700` ディレクトリ（`$XDG_RUNTIME_DIR/clipdeck/`）配下に `0600` で配置し、接続ごとに `SO_PEERCRED` と `/proc/<pid>/exe` で呼び出し元プロセスを検証します（`clipdeck.sock` は同一の `clipdeck` バイナリのみ、`clipdeck-bridge.sock` は `gnome-shell` のみ許可）。さらに外部 CLI からの履歴参照・操作（`clipdeck list` / `paste` 等）は既定で無効（`allow_cli_read = false`）とし、同一ユーザー権限の他プロセスによるサブプロセス経由の履歴ダンプを防ぎます。
- 履歴データベース（SQLite、`PRAGMA secure_delete = ON`）、外部 blob、サムネイル、設定ファイルは所有者のみ読み書き可能（ディレクトリ `0700`、ファイル `0600`）として保存されます。
- パスワードマネージャからのコピーは `x-kde-passwordManagerHint`、秘匿 MIME タイプ、既知のパスワードマネージャアプリ名、ユーザー設定の `excluded_apps` により除外します。秘密鍵・APIキー・認証情報付きURL等の高確度シークレットは既定（`sensitive_policy = "ephemeral"`）でディスクへ保存せず保護メモリ内に `sensitive_ttl_secs` 秒（既定120秒）だけマスク表示で一時保持し、期限切れ時にゼロ埋め破棄します（`Ctrl+P` で明示許可した場合のみ永続化、`config.toml` で `ignore` / `allow` へ変更可能）。
- ただし保存された通常履歴はローカルディスクに平文で保持されるため、フルディスク暗号化（LUKS 等）との併用を推奨します。
