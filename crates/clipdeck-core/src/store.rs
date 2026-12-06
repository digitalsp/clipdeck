//! SQLite（WAL + FTS5）による履歴の永続化と、外部 blob・サムネイルの管理
//!
//! 同じデータディレクトリを扱う [`Store`] は 1 プロセスにつき 1 個だけ存在することを前提とする
//!
//! blob は INSERT より先に書き出すため、別インスタンスが並行して
//! [`Store::prune_orphaned_blobs`] を実行すると、登録前の blob を削除してしまう

use std::borrow::Cow;
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{Cursor, ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, Statement, params, params_from_iter};

use crate::classify::{classify, file_uri_names, make_preview, text_stats};
use crate::error::{Error, IoContext, Result};
use crate::model::{
    ClipId, ClipKind, ClipPayload, ClipSummary, ColorValue, ExpressionKind, FilterKind,
    NewClipInput,
};
use crate::paths;

/// これを超えるペイロードは SQLite に入れず blob ファイルへ保存する
pub const INLINE_LIMIT: usize = 64 * 1024;
pub const THUMB_MAX_WIDTH: u32 = 360;
pub const THUMB_MAX_HEIGHT: u32 = 160;
pub const DB_FILE: &str = "clipdeck.db";
/// 表現（絵文字など）の使用履歴を種類ごとに保持する件数
const EXPRESSION_HISTORY_LIMIT: u32 = 64;
/// 全文検索に登録する本文の最大バイト数。巨大なログ全体を trigram 索引に入れると
/// 索引が本文の数倍に膨らむため、先頭部分だけを検索対象にする
const SEARCH_TEXT_LIMIT: usize = 32 * 1024;
/// trigram トークナイザは 3 文字未満の語を MATCH できない
const TRIGRAM_MIN_CHARS: usize = 3;

const SCHEMA_VERSION: i64 = 1;

// 一覧取得で本文の overflow ページを読まないよう、大きくなりうる列（search_text 以降）は
// 必ず表の末尾に置く。SQLite はレコードを先頭から順に読むため
const SCHEMA: &str = r"
CREATE TABLE clips (
    id            INTEGER PRIMARY KEY,
    hash          BLOB    NOT NULL UNIQUE,
    kind          INTEGER NOT NULL,
    mime_type     TEXT    NOT NULL,
    char_count    INTEGER NOT NULL,
    line_count    INTEGER NOT NULL,
    byte_size     INTEGER NOT NULL,
    source_app    TEXT,
    color         INTEGER,
    image_width   INTEGER,
    image_height  INTEGER,
    thumb_key     TEXT,
    pinned        INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    use_count     INTEGER NOT NULL DEFAULT 1,
    text_blob     TEXT,
    html_blob     TEXT,
    data_blob     TEXT,
    preview_text  TEXT    NOT NULL,
    search_text   TEXT    NOT NULL,
    text_inline   TEXT,
    html_inline   TEXT,
    data_inline   BLOB
);
CREATE INDEX clips_recent        ON clips(updated_at DESC, id DESC);
CREATE INDEX clips_pinned_recent ON clips(pinned, updated_at DESC, id DESC);
CREATE INDEX clips_kind_recent   ON clips(kind, updated_at DESC, id DESC);
CREATE INDEX clips_text_blob     ON clips(text_blob) WHERE text_blob IS NOT NULL;
CREATE INDEX clips_html_blob     ON clips(html_blob) WHERE html_blob IS NOT NULL;
CREATE INDEX clips_data_blob     ON clips(data_blob) WHERE data_blob IS NOT NULL;
CREATE INDEX clips_thumb_key     ON clips(thumb_key) WHERE thumb_key IS NOT NULL;

CREATE VIRTUAL TABLE clips_fts USING fts5(
    search_text,
    content = 'clips',
    content_rowid = 'id',
    tokenize = 'trigram'
);
CREATE TRIGGER clips_fts_insert AFTER INSERT ON clips BEGIN
    INSERT INTO clips_fts(rowid, search_text) VALUES (new.id, new.search_text);
END;
CREATE TRIGGER clips_fts_delete AFTER DELETE ON clips BEGIN
    INSERT INTO clips_fts(clips_fts, rowid, search_text) VALUES ('delete', old.id, old.search_text);
END;
CREATE TRIGGER clips_fts_update AFTER UPDATE OF search_text ON clips BEGIN
    INSERT INTO clips_fts(clips_fts, rowid, search_text) VALUES ('delete', old.id, old.search_text);
    INSERT INTO clips_fts(rowid, search_text) VALUES (new.id, new.search_text);
END;

CREATE TABLE expression_usage (
    kind         INTEGER NOT NULL,
    value        TEXT    NOT NULL,
    use_count    INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    PRIMARY KEY (kind, value)
) WITHOUT ROWID;
CREATE INDEX expression_recent ON expression_usage(kind, last_used_at DESC);
";

const SUMMARY_COLUMNS: &str = "id, kind, preview_text, char_count, line_count, byte_size, \
    mime_type, source_app, color, image_width, image_height, thumb_key, pinned, created_at, \
    updated_at, use_count";

// 1 つの WHERE に OR でまとめると部分インデックスを使えず全件走査になるため、列ごとの EXISTS に分ける
const BLOB_REFERENCED_SQL: &str = "SELECT EXISTS(SELECT 1 FROM clips WHERE text_blob = ?1)
    OR EXISTS(SELECT 1 FROM clips WHERE html_blob = ?1)
    OR EXISTS(SELECT 1 FROM clips WHERE data_blob = ?1)";
const THUMB_REFERENCED_SQL: &str = "SELECT EXISTS(SELECT 1 FROM clips WHERE thumb_key = ?1)";
/// これを超える数の短い検索語を含む SQL は文字列ごとに異なり再利用されにくいため、
/// ステートメントキャッシュへ入れない
const CACHED_LIKE_TERMS_MAX: usize = 3;
/// 1 回の検索クエリで処理する最大語数
const MAX_SEARCH_TERMS: usize = 32;
/// 1 回の一覧取得で返す最大件数
const MAX_LIST_LIMIT: u32 = 1000;
/// サムネイル生成時に許容する元画像の最大寸法・最大デコードメモリ
const MAX_DECODE_DIMENSION: u32 = 16_384;
const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertOutcome {
    pub id: ClipId,
    /// 既存の同一内容を更新した場合は `true`
    pub deduplicated: bool,
}

pub struct Store {
    conn: Connection,
    blobs_dir: PathBuf,
    thumbs_dir: PathBuf,
}

/// テキスト・HTML・バイナリの各部分の保存先
enum StoredPart<'a, T: ?Sized> {
    Inline(&'a T),
    Blob(String),
}

impl Store {
    /// `$XDG_DATA_HOME/clipdeck/clipdeck.db` を開く
    pub fn open_default() -> Result<Self> {
        let dir = paths::data_dir()?;
        Self::open(&dir.join(DB_FILE), &dir)
    }

    pub fn open(db_path: &Path, data_dir: &Path) -> Result<Self> {
        paths::ensure_private_dir(data_dir)?;
        let blobs_dir = data_dir.join("blobs");
        let thumbs_dir = data_dir.join("thumbs");
        for dir in [&blobs_dir, &thumbs_dir] {
            paths::ensure_private_dir(dir)?;
        }
        if let Some(parent) = db_path.parent() {
            paths::ensure_private_dir(parent)?;
        }
        let conn = Connection::open(db_path)?;
        configure(&conn)?;
        migrate(&conn)?;
        restrict_db_permissions(db_path)?;
        Ok(Self {
            conn,
            blobs_dir,
            thumbs_dir,
        })
    }

    pub fn blobs_dir(&self) -> &Path {
        &self.blobs_dir
    }

    pub fn thumbs_dir(&self) -> &Path {
        &self.thumbs_dir
    }

    pub fn insert(&mut self, input: &NewClipInput) -> Result<InsertOutcome> {
        self.insert_at(input, now_ms())
    }

    /// 時刻を指定して取り込む
    ///
    /// 同じ内容（BLAKE3 ハッシュが一致）が既にあれば新しい行を作らず、
    /// `updated_at`・`use_count`・`source_app` だけを更新する
    pub fn insert_at(&mut self, input: &NewClipInput, now: i64) -> Result<InsertOutcome> {
        let text = input.text.as_deref().filter(|t| !t.is_empty());
        let html = input.html.as_deref().filter(|h| !h.is_empty());
        let data = input.data.as_deref().filter(|d| !d.is_empty());
        if text.is_none_or(|t| t.trim().is_empty()) && data.is_none() {
            return Err(Error::InvalidInput(
                "空のクリップボード内容は保存しません".into(),
            ));
        }
        let hash = content_hash(text, html, data);
        let source_app = input.source_app.as_deref();

        let existing: Option<(i64, Option<String>)> = self
            .conn
            .prepare_cached("SELECT id, source_app FROM clips WHERE hash = ?1")?
            .query_row([hash.as_bytes()], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        if let Some((id, old_app)) = existing {
            self.touch_duplicate(id, old_app.as_deref(), source_app, now)?;
            return Ok(InsertOutcome {
                id: ClipId(id),
                deduplicated: true,
            });
        }

        // 分類・blob の書き出し・サムネイル生成は SQLite のトランザクション外で済ませ、
        // 書き込みロックを保持する時間を INSERT 1 文に限る
        let classification = classify(input);
        let kind = classification.kind;
        let is_image = kind == ClipKind::Image;
        let data_key = data
            .filter(|d| is_image || d.len() > INLINE_LIMIT)
            .map(content_key);
        let blobs_dir = &self.blobs_dir;
        let text_part = text.map(|t| store_part(blobs_dir, t, None)).transpose()?;
        let html_part = html.map(|h| store_part(blobs_dir, h, None)).transpose()?;
        let data_part = data
            .map(|d| store_part(blobs_dir, d, data_key.as_deref()))
            .transpose()?;

        let mut image_size = None;
        let mut thumb_key = None;
        if let (true, Some(bytes), Some(key)) = (is_image, data, data_key) {
            // デコードできない形式でも履歴には残し、サムネイルなしで表示する
            if let Ok(thumb) = make_thumbnail_png(bytes) {
                let path = thumb_file(&self.thumbs_dir, &key);
                if !path.exists() {
                    write_atomic(&path, &thumb.png)?;
                }
                image_size = Some((thumb.source_width, thumb.source_height));
                thumb_key = Some(key);
            }
        }

        let (preview, body) = match (kind, text) {
            (ClipKind::FileUris, Some(t)) => {
                let names = file_uri_names(t).join("\n");
                let body = format!("{names}\n{}", truncate_utf8(t, SEARCH_TEXT_LIMIT));
                (make_preview(&names), Cow::Owned(body))
            }
            (_, Some(t)) => (
                make_preview(t),
                Cow::Borrowed(truncate_utf8(t, SEARCH_TEXT_LIMIT)),
            ),
            (_, None) => (String::new(), Cow::Borrowed("")),
        };
        let search_text = search_text_with_app(source_app, &body);
        let (char_count, line_count) = text.map_or((0, 0), text_stats);
        let byte_size = [
            text.map(str::len),
            html.map(str::len),
            data.map(<[u8]>::len),
        ]
        .into_iter()
        .flatten()
        .sum::<usize>() as u64;

        let (text_inline, text_blob) = split_part(text_part);
        let (html_inline, html_blob) = split_part(html_part);
        let (data_inline, data_blob) = split_part(data_part);
        self.conn.execute(
            "INSERT INTO clips (hash, kind, mime_type, char_count, line_count, byte_size,
                 source_app, color, image_width, image_height, thumb_key, pinned, created_at,
                 updated_at, use_count, text_blob, html_blob, data_blob, preview_text,
                 search_text, text_inline, html_inline, data_inline)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?12, 1, ?13, ?14,
                 ?15, ?16, ?17, ?18, ?19, ?20)",
            params![
                hash.as_bytes(),
                kind.to_db(),
                input.mime_type,
                char_count,
                line_count,
                byte_size as i64,
                source_app,
                classification.color.map(|c| i64::from(c.to_u32())),
                image_size.map(|(w, _)| w),
                image_size.map(|(_, h)| h),
                thumb_key,
                now,
                text_blob,
                html_blob,
                data_blob,
                preview,
                search_text,
                text_inline,
                html_inline,
                data_inline,
            ],
        )?;
        Ok(InsertOutcome {
            id: ClipId(self.conn.last_insert_rowid()),
            deduplicated: false,
        })
    }

    /// 重複した取り込みで既存行を最新にし、コピー元が変わった場合は検索対象のアプリ名も差し替える
    fn touch_duplicate(
        &mut self,
        id: i64,
        old_app: Option<&str>,
        new_app: Option<&str>,
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE clips SET updated_at = ?2, use_count = use_count + 1 WHERE id = ?1",
            params![id, now],
        )?;
        // search_text を SET に含めると FTS 索引が再構築されるため、アプリ名が変わったときだけ更新する
        if let Some(app) = new_app.filter(|&app| Some(app) != old_app) {
            let current: String =
                tx.query_row("SELECT search_text FROM clips WHERE id = ?1", [id], |row| {
                    row.get(0)
                })?;
            let body = old_app
                .and_then(|old| current.strip_prefix(old))
                .and_then(|rest| rest.strip_prefix('\n'))
                .unwrap_or(&current);
            tx.execute(
                "UPDATE clips SET source_app = ?2, search_text = ?3 WHERE id = ?1",
                params![id, app, search_text_with_app(Some(app), body)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 貼り付けに使った回数を記録する。コピーした時系列順を保つため `updated_at` は変えない
    pub fn mark_used(&mut self, id: ClipId) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE clips SET use_count = use_count + 1 WHERE id = ?1",
            [id.0],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(id.0));
        }
        Ok(())
    }

    /// UI 向けの一覧。本文や画像は読み込まない
    ///
    /// `query` は空白区切りの AND 検索で、3 文字以上の語は FTS5（trigram）索引を使い、
    /// それより短い語は LIKE による部分一致で絞り込む
    pub fn list_summaries(
        &self,
        query: &str,
        filter: FilterKind,
        pinned_only: bool,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ClipSummary>> {
        let mut sql = format!("SELECT {SUMMARY_COLUMNS} FROM clips WHERE 1 = 1");
        let mut args: Vec<Value> = Vec::new();
        if pinned_only {
            sql.push_str(" AND pinned = 1");
        }
        if let Some(kinds) = filter.kinds() {
            let list = kinds
                .iter()
                .map(|k| k.to_db().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            sql.push_str(&format!(" AND kind IN ({list})"));
        }
        let mut fts_terms = Vec::new();
        let mut like_terms = 0;
        for term in query.split_whitespace().take(MAX_SEARCH_TERMS) {
            if term.chars().count() >= TRIGRAM_MIN_CHARS {
                fts_terms.push(format!("\"{}\"", term.replace('"', "\"\"")));
            } else {
                sql.push_str(" AND search_text LIKE ? ESCAPE '\\'");
                args.push(Value::Text(format!("%{}%", escape_like(term))));
                like_terms += 1;
            }
        }
        if !fts_terms.is_empty() {
            sql.push_str(" AND id IN (SELECT rowid FROM clips_fts WHERE clips_fts MATCH ?)");
            args.push(Value::Text(fts_terms.join(" AND ")));
        }
        sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?");
        args.push(Value::Integer(i64::from(limit.min(MAX_LIST_LIMIT))));
        args.push(Value::Integer(i64::from(offset)));

        let run = |stmt: &mut Statement<'_>| {
            stmt.query_map(params_from_iter(args), |row| self.row_to_summary(row))?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        };
        if like_terms > CACHED_LIKE_TERMS_MAX {
            run(&mut self.conn.prepare(&sql)?)
        } else {
            run(&mut *self.conn.prepare_cached(&sql)?)
        }
    }

    pub fn summary(&self, id: ClipId) -> Result<ClipSummary> {
        let sql = format!("SELECT {SUMMARY_COLUMNS} FROM clips WHERE id = ?1");
        self.conn
            .query_row(&sql, [id.0], |row| self.row_to_summary(row))
            .optional()?
            .ok_or(Error::NotFound(id.0))
    }

    fn row_to_summary(&self, row: &Row<'_>) -> rusqlite::Result<ClipSummary> {
        let kind_raw: i64 = row.get(1)?;
        let kind = ClipKind::from_db(kind_raw).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                1,
                rusqlite::types::Type::Integer,
                format!("unknown clip kind {kind_raw}").into(),
            )
        })?;
        let color: Option<i64> = row.get(8)?;
        let thumb_key: Option<String> = row.get(11)?;
        Ok(ClipSummary {
            id: ClipId(row.get(0)?),
            kind,
            preview_text: row.get(2)?,
            char_count: row.get(3)?,
            line_count: row.get(4)?,
            byte_size: row.get::<_, i64>(5)?.max(0) as u64,
            mime_type: row.get(6)?,
            source_app: row.get(7)?,
            color: color.map(|c| ColorValue::from_u32(c as u32)),
            image_width: row.get(9)?,
            image_height: row.get(10)?,
            thumb_path: thumb_key.and_then(|key| self.thumb_path(&key)),
            pinned: row.get(12)?,
            created_at: row.get(13)?,
            updated_at: row.get(14)?,
            use_count: row.get(15)?,
        })
    }

    /// 貼り付け用に本文・HTML・バイナリを読み込む
    pub fn load_payload(&self, id: ClipId) -> Result<ClipPayload> {
        type RawPayload = (
            i64,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<Vec<u8>>,
            Option<String>,
        );
        let raw: Option<RawPayload> = self
            .conn
            .query_row(
                "SELECT kind, mime_type, text_inline, text_blob, html_inline, html_blob,
                        data_inline, data_blob
                 FROM clips WHERE id = ?1",
                [id.0],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            kind,
            mime_type,
            text_inline,
            text_blob,
            html_inline,
            html_blob,
            data_inline,
            data_blob,
        )) = raw
        else {
            return Err(Error::NotFound(id.0));
        };
        let kind = ClipKind::from_db(kind)
            .ok_or_else(|| Error::InvalidInput(format!("不明な種別 {kind} です")))?;
        let text = match (text_inline, text_blob) {
            (Some(t), _) => Some(t),
            (None, Some(key)) => Some(String::from_utf8_lossy(&self.read_blob(&key)?).into_owned()),
            (None, None) => None,
        };
        let html = match (html_inline, html_blob) {
            (Some(h), _) => Some(h),
            (None, Some(key)) => Some(String::from_utf8_lossy(&self.read_blob(&key)?).into_owned()),
            (None, None) => None,
        };
        let data = match (data_inline, data_blob) {
            (Some(d), _) => Some(d),
            (None, Some(key)) => Some(self.read_blob(&key)?),
            (None, None) => None,
        };
        Ok(ClipPayload {
            id,
            kind,
            mime_type,
            text,
            html,
            data,
        })
    }

    /// ピン留め状態を反転し、反転後の状態を返す
    pub fn toggle_pin(&mut self, id: ClipId) -> Result<bool> {
        self.conn
            .query_row(
                "UPDATE clips SET pinned = 1 - pinned WHERE id = ?1 RETURNING pinned",
                [id.0],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound(id.0))
    }

    pub fn delete_item(&mut self, id: ClipId) -> Result<()> {
        let tx = self.conn.transaction()?;
        let files: Option<[Option<String>; 4]> = tx
            .query_row(
                "DELETE FROM clips WHERE id = ?1
                 RETURNING text_blob, html_blob, data_blob, thumb_key",
                [id.0],
                |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?]),
            )
            .optional()?;
        tx.commit()?;
        let Some([text_blob, html_blob, data_blob, thumb_key]) = files else {
            return Err(Error::NotFound(id.0));
        };
        // 同じ blob を別の行（HTML だけ異なる同一テキストなど）が参照している場合は残す
        for key in [text_blob, html_blob, data_blob].into_iter().flatten() {
            if !self.blob_referenced(&key)?
                && let Some(path) = self.blob_path(&key)
            {
                remove_if_exists(&path)?;
            }
        }
        if let Some(key) = thumb_key {
            let referenced: bool = self
                .conn
                .prepare_cached(THUMB_REFERENCED_SQL)?
                .query_row([&key], |row| row.get(0))?;
            if !referenced && let Some(path) = self.thumb_path(&key) {
                remove_if_exists(&path)?;
            }
        }
        Ok(())
    }

    /// ピン留め以外の全項目を削除し、削除件数を返す
    pub fn clear_unpinned(&mut self) -> Result<u64> {
        self.clear_unpinned_with_checkpoint(true)
    }

    /// ピン留め以外の全項目を削除する。`checkpoint` が `true` のとき WAL をトランケートする
    pub fn clear_unpinned_with_checkpoint(&mut self, checkpoint: bool) -> Result<u64> {
        let removed = self
            .conn
            .execute("DELETE FROM clips WHERE pinned = 0", [])?;
        self.prune_orphaned_blobs()?;
        if checkpoint {
            // WAL に削除前の平文が残らないようトランケートする
            let _ = self
                .conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        }
        Ok(removed as u64)
    }

    /// ピン留め以外の項目を新しい順に `max_unpinned` 件だけ残し、削除件数を返す
    pub fn prune_history(&mut self, max_unpinned: u32) -> Result<u64> {
        let removed = self.conn.execute(
            "DELETE FROM clips WHERE id IN (
                 SELECT id FROM clips WHERE pinned = 0
                 ORDER BY updated_at DESC, id DESC LIMIT -1 OFFSET ?1)",
            [max_unpinned],
        )?;
        if removed > 0 {
            self.prune_orphaned_blobs()?;
        }
        Ok(removed as u64)
    }

    /// どの行からも参照されていない blob とサムネイルを削除し、削除数を返す
    pub fn prune_orphaned_blobs(&self) -> Result<u64> {
        let mut blobs = HashSet::new();
        let mut thumbs = HashSet::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT text_blob, html_blob, data_blob, thumb_key FROM clips
                 WHERE text_blob IS NOT NULL OR html_blob IS NOT NULL
                    OR data_blob IS NOT NULL OR thumb_key IS NOT NULL",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                for i in 0..3 {
                    if let Some(key) = row.get::<_, Option<String>>(i)? {
                        blobs.insert(key);
                    }
                }
                if let Some(key) = row.get::<_, Option<String>>(3)? {
                    thumbs.insert(key);
                }
            }
        }
        let mut removed = 0;
        removed += remove_unreferenced(&self.blobs_dir, &blobs, |name| {
            is_hex_key(name).then_some(name)
        })?;
        removed += remove_unreferenced(&self.thumbs_dir, &thumbs, |name| {
            name.strip_suffix(".png").filter(|stem| is_hex_key(stem))
        })?;
        Ok(removed)
    }

    pub fn count(&self) -> Result<u64> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM clips", [], |row| row.get(0))?;
        Ok(n.max(0) as u64)
    }

    pub fn record_expression_use(&mut self, kind: ExpressionKind, value: &str) -> Result<()> {
        self.record_expression_use_at(kind, value, now_ms())
    }

    pub fn record_expression_use_at(
        &mut self,
        kind: ExpressionKind,
        value: &str,
        now: i64,
    ) -> Result<()> {
        if value.is_empty() {
            return Err(Error::InvalidInput("空の表現は記録しません".into()));
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO expression_usage (kind, value, use_count, last_used_at)
             VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(kind, value) DO UPDATE
                 SET use_count = use_count + 1, last_used_at = excluded.last_used_at",
            params![kind.to_db(), value, now],
        )?;
        tx.execute(
            "DELETE FROM expression_usage WHERE kind = ?1 AND value NOT IN (
                 SELECT value FROM expression_usage WHERE kind = ?1
                 ORDER BY last_used_at DESC LIMIT ?2)",
            params![kind.to_db(), EXPRESSION_HISTORY_LIMIT],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 最近使った表現を新しい順に返す
    pub fn recent_expressions(&self, kind: ExpressionKind, limit: u32) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT value FROM expression_usage WHERE kind = ?1
             ORDER BY last_used_at DESC, use_count DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![kind.to_db(), limit], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()
            .map_err(Error::from)
    }

    fn blob_path(&self, key: &str) -> Option<PathBuf> {
        is_hex_key(key).then(|| self.blobs_dir.join(key))
    }

    fn thumb_path(&self, key: &str) -> Option<PathBuf> {
        is_hex_key(key).then(|| thumb_file(&self.thumbs_dir, key))
    }

    fn read_blob(&self, key: &str) -> Result<Vec<u8>> {
        let Some(path) = self.blob_path(key) else {
            return Err(Error::BlobMissing(key.to_owned()));
        };
        match std::fs::read(path) {
            Ok(bytes) => Ok(bytes),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                Err(Error::BlobMissing(key.to_owned()))
            }
            Err(err) => Err(Error::io(format!("blob {key} を読み込めません"), err)),
        }
    }

    fn blob_referenced(&self, key: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(BLOB_REFERENCED_SQL)?
            .query_row([key], |row| row.get(0))?)
    }
}

fn thumb_file(thumbs_dir: &Path, key: &str) -> PathBuf {
    thumbs_dir.join(format!("{key}.png"))
}

/// `INLINE_LIMIT` を超える部分を blob として書き出す。`key` には計算済みの [`content_key`] を渡せる
fn store_part<'a, T: AsRef<[u8]> + ?Sized>(
    blobs_dir: &Path,
    value: &'a T,
    key: Option<&str>,
) -> Result<StoredPart<'a, T>> {
    let bytes = value.as_ref();
    if bytes.len() <= INLINE_LIMIT {
        return Ok(StoredPart::Inline(value));
    }
    let key = key.map_or_else(|| content_key(bytes), str::to_owned);
    let path = blobs_dir.join(&key);
    // 内容アドレスなので、既存ファイルは同一内容として再利用する
    if !path.exists() {
        write_atomic(&path, bytes)?;
    }
    Ok(StoredPart::Blob(key))
}

fn configure(conn: &Connection) -> Result<()> {
    // PRAGMA journal_mode は結果行を返すため pragma_update ではなく query_row で実行する
    let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

fn restrict_db_permissions(db_path: &Path) -> Result<()> {
    let base = db_path.as_os_str();
    let mut candidates = vec![db_path.to_path_buf()];
    for suffix in ["-wal", "-shm"] {
        let mut s = base.to_os_string();
        s.push(suffix);
        candidates.push(PathBuf::from(s));
    }
    for path in candidates {
        match std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(Error::io(
                    format!("{} の権限を 0600 に設定できません", path.display()),
                    err,
                ));
            }
        }
    }
    Ok(())
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version == 0 {
        conn.execute_batch(&format!(
            "BEGIN; {SCHEMA} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"
        ))?;
    } else if version != SCHEMA_VERSION {
        return Err(Error::InvalidInput(format!(
            "未対応のデータベースバージョン {version} です"
        )));
    }
    Ok(())
}

/// blob ファイル名とサムネイル名に使う内容アドレス
fn content_key(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// コピー元アプリ名でも検索できるよう、アプリ名を先頭行として本文に付ける
fn search_text_with_app(source_app: Option<&str>, body: &str) -> String {
    match source_app {
        Some(app) => format!("{app}\n{body}"),
        None => body.to_owned(),
    }
}

fn split_part<T: ?Sized>(part: Option<StoredPart<'_, T>>) -> (Option<&T>, Option<String>) {
    match part {
        Some(StoredPart::Inline(bytes)) => (Some(bytes), None),
        Some(StoredPart::Blob(key)) => (None, Some(key)),
        None => (None, None),
    }
}

/// 各部分を種類タグと長さで区切ってハッシュし、部分の境界をまたいだ衝突を防ぐ
fn content_hash(text: Option<&str>, html: Option<&str>, data: Option<&[u8]>) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    let parts = [
        (b't', text.map(str::as_bytes)),
        (b'h', html.map(str::as_bytes)),
        (b'd', data),
    ];
    for (tag, part) in parts {
        if let Some(bytes) = part {
            hasher.update(&[tag]);
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
    }
    hasher.finalize()
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn escape_like(term: &str) -> String {
    let mut out = String::with_capacity(term.len());
    for c in term.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn is_hex_key(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(Error::io(
            format!("{} を削除できません", path.display()),
            err,
        )),
    }
}

fn remove_unreferenced(
    dir: &Path,
    referenced: &HashSet<String>,
    key_of: impl Fn(&str) -> Option<&str>,
) -> Result<u64> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(0),
        Err(err) => {
            return Err(Error::io(
                format!("{} を列挙できません", dir.display()),
                err,
            ));
        }
    };
    let mut removed = 0;
    for entry in entries {
        let entry = entry.io_context(|| format!("{} を列挙できません", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // 一時ファイルなど命名規則に合わないものは対象外にする
        let Some(key) = key_of(name) else { continue };
        if !referenced.contains(key) {
            remove_if_exists(&entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// 一時ファイルへ書き込んで fsync した後に rename し、途中で落ちても壊れたファイルを残さない
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{file_name}.tmp.{}.{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .io_context(|| format!("{} を作成できません", tmp.display()))?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .io_context(|| format!("{} の権限を設定できません", tmp.display()))?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .io_context(|| format!("{} へ書き込めません", tmp.display()))?;
        std::fs::rename(&tmp, path)
            .io_context(|| format!("{} を {} へ移動できません", tmp.display(), path.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub struct Thumbnail {
    pub png: Vec<u8>,
    pub source_width: u32,
    pub source_height: u32,
    pub width: u32,
    pub height: u32,
}

/// 縦横比を保って最大 360×160 に縮小した PNG を作る（拡大はしない）
///
/// 角丸は表示倍率に合わせて UI 側で描くため、ここでは矩形のまま保存する
pub fn make_thumbnail_png(data: &[u8]) -> Result<Thumbnail> {
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .io_context(|| "画像形式を判定できません".to_owned())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    reader.limits(limits);
    let image = reader.decode()?;
    let (source_width, source_height) = (image.width(), image.height());
    let thumb = if source_width > THUMB_MAX_WIDTH || source_height > THUMB_MAX_HEIGHT {
        image.thumbnail(THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT)
    } else {
        image
    };
    let thumb = image::DynamicImage::ImageRgba8(thumb.into_rgba8());
    let mut png = Vec::new();
    thumb.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok(Thumbnail {
        png,
        source_width,
        source_height,
        width: thumb.width(),
        height: thumb.height(),
    })
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClipHints;

    struct Fixture {
        _dir: tempfile::TempDir,
        store: Store,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db/clipdeck.db"), dir.path()).unwrap();
        Fixture { _dir: dir, store }
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        });
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn noisy_png(width: u32, height: u32) -> Vec<u8> {
        // 圧縮が効かない画素値にして、確実に INLINE_LIMIT を超えるサイズにする
        let mut state = 0x1234_5678_u32;
        let img = image::RgbaImage::from_fn(width, height, |_, _| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            image::Rgba(state.to_le_bytes())
        });
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn ids(items: &[ClipSummary]) -> Vec<i64> {
        items.iter().map(|s| s.id.0).collect()
    }

    fn list(store: &Store, query: &str) -> Vec<ClipSummary> {
        store
            .list_summaries(query, FilterKind::All, false, 100, 0)
            .unwrap()
    }

    #[test]
    fn opens_with_wal_and_expected_pragmas() {
        let f = fixture();
        let mode: String = f
            .store
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let sync: i64 = f
            .store
            .conn
            .query_row("PRAGMA synchronous", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sync, 1);
        let fk: i64 = f
            .store
            .conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
        let temp: i64 = f
            .store
            .conn
            .query_row("PRAGMA temp_store", [], |r| r.get(0))
            .unwrap();
        assert_eq!(temp, 2);
    }

    #[test]
    fn reopening_existing_database_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("clipdeck.db");
        {
            let mut store = Store::open(&db, dir.path()).unwrap();
            store.insert(&NewClipInput::text("persist me")).unwrap();
        }
        let store = Store::open(&db, dir.path()).unwrap();
        assert_eq!(store.count().unwrap(), 1);
    }

    #[test]
    fn insert_classifies_and_summarizes_text() {
        let mut f = fixture();
        let out = f
            .store
            .insert_at(
                &NewClipInput::text("#ff8800").with_source_app("firefox"),
                1000,
            )
            .unwrap();
        assert!(!out.deduplicated);
        let s = f.store.summary(out.id).unwrap();
        assert_eq!(s.kind, ClipKind::Color);
        assert_eq!(s.color, Some(ColorValue::rgb(0xff, 0x88, 0x00)));
        assert_eq!(s.preview_text, "#ff8800");
        assert_eq!((s.char_count, s.line_count, s.byte_size), (7, 1, 7));
        assert_eq!(s.source_app.as_deref(), Some("firefox"));
        assert_eq!((s.created_at, s.updated_at, s.use_count), (1000, 1000, 1));
        assert!(!s.pinned);
        assert!(s.thumb_path.is_none());
    }

    #[test]
    fn empty_input_is_rejected() {
        let mut f = fixture();
        assert!(matches!(
            f.store.insert(&NewClipInput::text("   \n")),
            Err(Error::InvalidInput(_))
        ));
        assert!(matches!(
            f.store.insert(&NewClipInput::default()),
            Err(Error::InvalidInput(_))
        ));
    }

    #[test]
    fn duplicate_content_updates_existing_row() {
        let mut f = fixture();
        let first = f
            .store
            .insert_at(&NewClipInput::text("same").with_source_app("a"), 1)
            .unwrap();
        f.store.insert_at(&NewClipInput::text("other"), 2).unwrap();
        let second = f
            .store
            .insert_at(&NewClipInput::text("same").with_source_app("b"), 3)
            .unwrap();
        assert!(second.deduplicated);
        assert_eq!(first.id, second.id);
        assert_eq!(f.store.count().unwrap(), 2);
        let s = f.store.summary(first.id).unwrap();
        assert_eq!((s.created_at, s.updated_at, s.use_count), (1, 3, 2));
        assert_eq!(s.source_app.as_deref(), Some("b"));

        // コピー元が不明な再コピーでは既存のコピー元を残す
        f.store.insert_at(&NewClipInput::text("same"), 4).unwrap();
        assert_eq!(
            f.store.summary(first.id).unwrap().source_app.as_deref(),
            Some("b")
        );

        // 再コピーされた項目が先頭に来る
        assert_eq!(ids(&list(&f.store, ""))[0], first.id.0);
    }

    #[test]
    fn html_variant_is_a_distinct_item() {
        let mut f = fixture();
        let plain = f.store.insert(&NewClipInput::text("hello")).unwrap();
        let mut rich = NewClipInput::text("hello");
        rich.html = Some("<b>hello</b>".into());
        let rich = f.store.insert(&rich).unwrap();
        assert_ne!(plain.id, rich.id);
        assert_eq!(f.store.summary(rich.id).unwrap().kind, ClipKind::RichText);
        let payload = f.store.load_payload(rich.id).unwrap();
        assert_eq!(payload.html.as_deref(), Some("<b>hello</b>"));
        assert_eq!(payload.plain_text(), Some("hello"));
    }

    #[test]
    fn large_text_goes_to_blob_and_loads_back() {
        let mut f = fixture();
        let big = "日本語テキスト🚀\n".repeat(10_000);
        assert!(big.len() > INLINE_LIMIT);
        let out = f.store.insert(&NewClipInput::text(big.clone())).unwrap();
        let key = blake3::hash(big.as_bytes()).to_hex().to_string();
        assert!(f.store.blobs_dir().join(&key).is_file());
        let inline: Option<String> = f
            .store
            .conn
            .query_row(
                "SELECT text_inline FROM clips WHERE id = ?1",
                [out.id.0],
                |r| r.get(0),
            )
            .unwrap();
        assert!(inline.is_none());
        assert_eq!(
            f.store.load_payload(out.id).unwrap().text.as_deref(),
            Some(big.as_str())
        );
        let s = f.store.summary(out.id).unwrap();
        assert!(s.preview_text.chars().count() <= 240);
        assert_eq!(s.line_count, 10_000);
    }

    #[test]
    fn image_gets_dimensions_thumbnail_and_blob() {
        let mut f = fixture();
        let data = noisy_png(800, 600);
        assert!(data.len() > INLINE_LIMIT);
        let out = f
            .store
            .insert(&NewClipInput::image("image/png", data.clone()))
            .unwrap();
        let s = f.store.summary(out.id).unwrap();
        assert_eq!(s.kind, ClipKind::Image);
        assert_eq!((s.image_width, s.image_height), (Some(800), Some(600)));
        assert_eq!(s.byte_size, data.len() as u64);
        let thumb_path = s.thumb_path.unwrap();
        let thumb = image::open(&thumb_path).unwrap();
        // 800x600 を 360x160 に収めると高さが制約になる
        assert_eq!((thumb.width(), thumb.height()), (213, 160));

        let payload = f.store.load_payload(out.id).unwrap();
        assert_eq!(payload.data.as_deref(), Some(data.as_slice()));
        assert_eq!(payload.mime_type, "image/png");
    }

    #[test]
    fn small_image_is_not_upscaled_and_stays_inline() {
        let mut f = fixture();
        let data = png(40, 20);
        assert!(data.len() <= INLINE_LIMIT);
        let out = f
            .store
            .insert(&NewClipInput::image("image/png", data))
            .unwrap();
        let s = f.store.summary(out.id).unwrap();
        let thumb = image::open(s.thumb_path.unwrap()).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (40, 20));
        assert_eq!(std::fs::read_dir(f.store.blobs_dir()).unwrap().count(), 0);
    }

    #[test]
    fn undecodable_image_is_kept_without_thumbnail() {
        let mut f = fixture();
        let out = f
            .store
            .insert(&NewClipInput::image("image/png", vec![1, 2, 3, 4]))
            .unwrap();
        let s = f.store.summary(out.id).unwrap();
        assert_eq!(s.kind, ClipKind::Image);
        assert!(s.thumb_path.is_none());
        assert_eq!(s.image_width, None);
    }

    #[test]
    fn thumbnail_respects_both_bounds() {
        let wide = make_thumbnail_png(&png(1000, 100)).unwrap();
        assert_eq!((wide.width, wide.height), (360, 36));
        let tall = make_thumbnail_png(&png(100, 1000)).unwrap();
        assert_eq!((tall.width, tall.height), (16, 160));
        assert_eq!((tall.source_width, tall.source_height), (100, 1000));
        assert!(make_thumbnail_png(b"not an image").is_err());
    }

    #[test]
    fn full_text_search_supports_japanese_and_short_terms() {
        let mut f = fixture();
        let a = f
            .store
            .insert_at(&NewClipInput::text("東京都の天気予報"), 1)
            .unwrap();
        let b = f
            .store
            .insert_at(&NewClipInput::text("Rust programming"), 2)
            .unwrap();
        let c = f
            .store
            .insert_at(&NewClipInput::text("rust と 天気"), 3)
            .unwrap();

        assert_eq!(ids(&list(&f.store, "天気予報")), vec![a.id.0]);
        assert_eq!(ids(&list(&f.store, "RUST")), vec![c.id.0, b.id.0]);
        assert_eq!(ids(&list(&f.store, "天気")), vec![c.id.0, a.id.0]);
        assert_eq!(ids(&list(&f.store, "rust 天気")), vec![c.id.0]);
        assert_eq!(ids(&list(&f.store, "gram")), vec![b.id.0]);
        assert!(list(&f.store, "存在しない語").is_empty());
    }

    #[test]
    fn search_escapes_special_characters() {
        let mut f = fixture();
        let pct = f
            .store
            .insert_at(&NewClipInput::text("100% done"), 1)
            .unwrap();
        f.store
            .insert_at(&NewClipInput::text("1000 items"), 2)
            .unwrap();
        let quote = f
            .store
            .insert_at(&NewClipInput::text("say \"hello\" now"), 3)
            .unwrap();
        assert_eq!(ids(&list(&f.store, "0%")), vec![pct.id.0]);
        assert_eq!(ids(&list(&f.store, "\"hello\"")), vec![quote.id.0]);
        assert!(list(&f.store, "_").is_empty());
        assert!(list(&f.store, "AND OR NOT").is_empty());
    }

    #[test]
    fn filters_pinned_only_and_pagination() {
        let mut f = fixture();
        let text = f
            .store
            .insert_at(&NewClipInput::text("plain words"), 1)
            .unwrap();
        let url = f
            .store
            .insert_at(&NewClipInput::text("https://example.com"), 2)
            .unwrap();
        let img = f
            .store
            .insert_at(&NewClipInput::image("image/png", png(4, 4)), 3)
            .unwrap();
        let code = f
            .store
            .insert_at(&NewClipInput::text("fn main() {\n    run();\n}"), 4)
            .unwrap();

        let by = |filter| ids(&f.store.list_summaries("", filter, false, 100, 0).unwrap());
        assert_eq!(
            by(FilterKind::All),
            vec![code.id.0, img.id.0, url.id.0, text.id.0]
        );
        assert_eq!(by(FilterKind::Text), vec![text.id.0]);
        assert_eq!(by(FilterKind::Image), vec![img.id.0]);
        assert_eq!(by(FilterKind::LinkOrCode), vec![code.id.0, url.id.0]);

        assert!(f.store.toggle_pin(url.id).unwrap());
        let pinned = f
            .store
            .list_summaries("", FilterKind::All, true, 100, 0)
            .unwrap();
        assert_eq!(ids(&pinned), vec![url.id.0]);
        assert!(pinned[0].pinned);

        let page = f
            .store
            .list_summaries("", FilterKind::All, false, 2, 1)
            .unwrap();
        assert_eq!(ids(&page), vec![img.id.0, url.id.0]);
    }

    #[test]
    fn list_uses_indexes() {
        let f = fixture();
        let plan: Vec<String> = f
            .store
            .conn
            .prepare(&format!(
                "EXPLAIN QUERY PLAN SELECT {SUMMARY_COLUMNS} FROM clips WHERE 1 = 1
                 ORDER BY updated_at DESC, id DESC LIMIT 10"
            ))
            .unwrap()
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(plan.iter().any(|p| p.contains("clips_recent")), "{plan:?}");
        assert!(!plan.iter().any(|p| p.contains("TEMP B-TREE")), "{plan:?}");
    }

    #[test]
    fn toggle_pin_and_missing_ids() {
        let mut f = fixture();
        let out = f.store.insert(&NewClipInput::text("x")).unwrap();
        assert!(f.store.toggle_pin(out.id).unwrap());
        assert!(!f.store.toggle_pin(out.id).unwrap());
        let missing = ClipId(999);
        assert!(matches!(
            f.store.toggle_pin(missing),
            Err(Error::NotFound(999))
        ));
        assert!(matches!(
            f.store.delete_item(missing),
            Err(Error::NotFound(999))
        ));
        assert!(matches!(
            f.store.load_payload(missing),
            Err(Error::NotFound(999))
        ));
        assert!(matches!(
            f.store.mark_used(missing),
            Err(Error::NotFound(999))
        ));
    }

    #[test]
    fn mark_used_keeps_copy_order() {
        let mut f = fixture();
        let a = f.store.insert_at(&NewClipInput::text("a"), 1).unwrap();
        let b = f.store.insert_at(&NewClipInput::text("b"), 2).unwrap();
        assert_eq!(ids(&list(&f.store, "")), vec![b.id.0, a.id.0]);
        f.store.mark_used(a.id).unwrap();
        assert_eq!(ids(&list(&f.store, "")), vec![b.id.0, a.id.0]);
        let summary = f.store.summary(a.id).unwrap();
        assert_eq!(summary.updated_at, 1);
        assert_eq!(summary.use_count, 2);
    }

    #[test]
    fn delete_removes_row_index_and_files() {
        let mut f = fixture();
        let data = noisy_png(300, 300);
        let out = f
            .store
            .insert(&NewClipInput::image("image/png", data.clone()))
            .unwrap();
        let key = blake3::hash(&data).to_hex().to_string();
        let thumb = f.store.summary(out.id).unwrap().thumb_path.unwrap();
        assert!(f.store.blobs_dir().join(&key).exists());
        assert!(thumb.exists());

        let text = f
            .store
            .insert(&NewClipInput::text("searchable words"))
            .unwrap();
        f.store.delete_item(text.id).unwrap();
        assert!(list(&f.store, "searchable").is_empty());

        f.store.delete_item(out.id).unwrap();
        assert!(!f.store.blobs_dir().join(&key).exists());
        assert!(!thumb.exists());
        assert_eq!(f.store.count().unwrap(), 0);
    }

    #[test]
    fn delete_keeps_blob_shared_with_other_row() {
        let mut f = fixture();
        let big = "x".repeat(INLINE_LIMIT + 1);
        let a = f.store.insert(&NewClipInput::text(big.clone())).unwrap();
        let mut rich = NewClipInput::text(big.clone());
        rich.html = Some("<p>x</p>".into());
        let b = f.store.insert(&rich).unwrap();
        f.store.delete_item(a.id).unwrap();
        assert_eq!(
            f.store.load_payload(b.id).unwrap().text.as_deref(),
            Some(big.as_str())
        );
    }

    #[test]
    fn missing_blob_is_reported() {
        let mut f = fixture();
        let big = "y".repeat(INLINE_LIMIT + 1);
        let out = f.store.insert(&NewClipInput::text(big.clone())).unwrap();
        let key = blake3::hash(big.as_bytes()).to_hex().to_string();
        std::fs::remove_file(f.store.blobs_dir().join(&key)).unwrap();
        assert!(matches!(f.store.load_payload(out.id), Err(Error::BlobMissing(k)) if k == key));
    }

    #[test]
    fn clear_unpinned_keeps_pinned_items() {
        let mut f = fixture();
        let keep = f.store.insert_at(&NewClipInput::text("keep"), 1).unwrap();
        f.store.insert_at(&NewClipInput::text("drop1"), 2).unwrap();
        f.store
            .insert_at(&NewClipInput::text("z".repeat(INLINE_LIMIT + 10)), 3)
            .unwrap();
        f.store.toggle_pin(keep.id).unwrap();
        assert_eq!(f.store.clear_unpinned().unwrap(), 2);
        assert_eq!(ids(&list(&f.store, "")), vec![keep.id.0]);
        assert_eq!(std::fs::read_dir(f.store.blobs_dir()).unwrap().count(), 0);
        assert_eq!(ids(&list(&f.store, "keep")), vec![keep.id.0]);
    }

    #[test]
    fn prune_history_keeps_newest_unpinned_and_all_pinned() {
        let mut f = fixture();
        let mut all = Vec::new();
        for i in 0..10 {
            all.push(
                f.store
                    .insert_at(&NewClipInput::text(format!("item {i}")), i)
                    .unwrap(),
            );
        }
        f.store.toggle_pin(all[0].id).unwrap();
        assert_eq!(f.store.prune_history(3).unwrap(), 6);
        assert_eq!(
            ids(&list(&f.store, "")),
            vec![all[9].id.0, all[8].id.0, all[7].id.0, all[0].id.0]
        );
        assert_eq!(f.store.prune_history(3).unwrap(), 0);
    }

    #[test]
    fn prune_orphaned_blobs_removes_only_unreferenced_files() {
        let mut f = fixture();
        let big = "k".repeat(INLINE_LIMIT + 1);
        f.store.insert(&NewClipInput::text(big.clone())).unwrap();
        let orphan = "a".repeat(64);
        std::fs::write(f.store.blobs_dir().join(&orphan), b"x").unwrap();
        std::fs::write(f.store.thumbs_dir().join(format!("{orphan}.png")), b"x").unwrap();
        std::fs::write(f.store.blobs_dir().join(".tmp-file"), b"x").unwrap();

        assert_eq!(f.store.prune_orphaned_blobs().unwrap(), 2);
        let key = blake3::hash(big.as_bytes()).to_hex().to_string();
        assert!(f.store.blobs_dir().join(key).exists());
        assert!(f.store.blobs_dir().join(".tmp-file").exists());
    }

    #[test]
    fn file_uri_preview_lists_names() {
        let mut f = fixture();
        let mut input =
            NewClipInput::text("file:///home/u/report%202024.pdf\nfile:///home/u/b.png");
        input.mime_type = "text/uri-list".into();
        input.hints = ClipHints {
            offered_mime_types: vec!["text/uri-list".into()],
            password_manager_hint: None,
        };
        let out = f.store.insert(&input).unwrap();
        let s = f.store.summary(out.id).unwrap();
        assert_eq!(s.kind, ClipKind::FileUris);
        assert_eq!(s.preview_text, "report 2024.pdf\nb.png");
        assert_eq!(ids(&list(&f.store, "report 2024")), vec![out.id.0]);
    }

    #[test]
    fn expression_usage_is_recorded_and_bounded() {
        let mut f = fixture();
        f.store
            .record_expression_use_at(ExpressionKind::Emoji, "😀", 1)
            .unwrap();
        f.store
            .record_expression_use_at(ExpressionKind::Emoji, "🎉", 2)
            .unwrap();
        f.store
            .record_expression_use_at(ExpressionKind::Emoji, "😀", 3)
            .unwrap();
        f.store
            .record_expression_use_at(ExpressionKind::Symbol, "→", 4)
            .unwrap();
        assert_eq!(
            f.store
                .recent_expressions(ExpressionKind::Emoji, 10)
                .unwrap(),
            vec!["😀", "🎉"]
        );
        assert_eq!(
            f.store
                .recent_expressions(ExpressionKind::Symbol, 10)
                .unwrap(),
            vec!["→"]
        );
        assert!(
            f.store
                .recent_expressions(ExpressionKind::Kaomoji, 10)
                .unwrap()
                .is_empty()
        );
        assert!(
            f.store
                .record_expression_use(ExpressionKind::Emoji, "")
                .is_err()
        );

        for i in 0..100 {
            f.store
                .record_expression_use_at(ExpressionKind::Kaomoji, &format!("k{i}"), 10 + i)
                .unwrap();
        }
        let recent = f
            .store
            .recent_expressions(ExpressionKind::Kaomoji, 1000)
            .unwrap();
        assert_eq!(recent.len(), EXPRESSION_HISTORY_LIMIT as usize);
        assert_eq!(recent[0], "k99");
    }

    #[test]
    fn write_atomic_replaces_file_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.bin");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn helpers_behave() {
        assert_eq!(truncate_utf8("あいう", 4), "あ");
        assert_eq!(truncate_utf8("abc", 10), "abc");
        assert_eq!(escape_like("50%_a\\"), "50\\%\\_a\\\\");
        assert!(is_hex_key(&"0f".repeat(32)));
        assert!(!is_hex_key(&"0F".repeat(32)));
        assert_ne!(
            content_hash(Some("ab"), None, None),
            content_hash(Some("a"), Some("b"), None)
        );
    }

    #[test]
    fn image_blob_and_thumbnail_share_one_content_key() {
        let mut f = fixture();
        let data = noisy_png(400, 300);
        assert!(data.len() > INLINE_LIMIT);
        let out = f
            .store
            .insert(&NewClipInput::image("image/png", data.clone()))
            .unwrap();
        let (data_blob, thumb_key): (Option<String>, Option<String>) = f
            .store
            .conn
            .query_row(
                "SELECT data_blob, thumb_key FROM clips WHERE id = ?1",
                [out.id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let key = blake3::hash(&data).to_hex().to_string();
        assert_eq!(data_blob.as_deref(), Some(key.as_str()));
        assert_eq!(thumb_key.as_deref(), Some(key.as_str()));
        assert!(f.store.blobs_dir().join(&key).is_file());
        assert!(f.store.thumbs_dir().join(format!("{key}.png")).is_file());
    }

    #[test]
    fn inline_text_and_html_are_stored_as_sqlite_text() {
        let mut f = fixture();
        let mut input = NewClipInput::text("日本語 🚀");
        input.html = Some("<b>日本語</b>".into());
        let out = f.store.insert(&input).unwrap();
        let types: (String, String) = f
            .store
            .conn
            .query_row(
                "SELECT typeof(text_inline), typeof(html_inline) FROM clips WHERE id = ?1",
                [out.id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(types, ("text".to_owned(), "text".to_owned()));
        let payload = f.store.load_payload(out.id).unwrap();
        assert_eq!(payload.text.as_deref(), Some("日本語 🚀"));
        assert_eq!(payload.html.as_deref(), Some("<b>日本語</b>"));
    }

    #[test]
    fn duplicate_insert_does_not_write_blobs_again() {
        let mut f = fixture();
        let big = "d".repeat(INLINE_LIMIT + 1);
        let first = f.store.insert(&NewClipInput::text(big.clone())).unwrap();
        let key = blake3::hash(big.as_bytes()).to_hex().to_string();
        std::fs::remove_file(f.store.blobs_dir().join(&key)).unwrap();

        let second = f.store.insert(&NewClipInput::text(big)).unwrap();
        assert!(second.deduplicated);
        assert_eq!(first.id, second.id);
        assert!(!f.store.blobs_dir().join(&key).exists());
    }

    #[test]
    fn reference_checks_use_partial_indexes() {
        let f = fixture();
        let plan = |sql: &str| -> Vec<String> {
            f.store
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(["0".repeat(64)], |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let blob_plan = plan(BLOB_REFERENCED_SQL);
        for index in ["clips_text_blob", "clips_html_blob", "clips_data_blob"] {
            assert!(
                blob_plan.iter().any(|p| p.contains(index)),
                "{index}: {blob_plan:?}"
            );
        }
        assert!(
            !blob_plan.iter().any(|p| p.starts_with("SCAN clips")),
            "{blob_plan:?}"
        );
        let thumb_plan = plan(THUMB_REFERENCED_SQL);
        assert!(
            thumb_plan.iter().any(|p| p.contains("clips_thumb_key")),
            "{thumb_plan:?}"
        );
        assert!(
            !thumb_plan.iter().any(|p| p.starts_with("SCAN clips")),
            "{thumb_plan:?}"
        );
    }

    #[test]
    fn source_app_is_searchable_and_follows_recopy() {
        let mut f = fixture();
        let a = f
            .store
            .insert_at(
                &NewClipInput::text("hello world").with_source_app("Firefox"),
                1,
            )
            .unwrap();
        let b = f
            .store
            .insert_at(&NewClipInput::text("ls -la").with_source_app("Terminal"), 2)
            .unwrap();
        let c = f
            .store
            .insert_at(&NewClipInput::text("no source"), 3)
            .unwrap();
        assert_eq!(ids(&list(&f.store, "firefox")), vec![a.id.0]);
        assert_eq!(ids(&list(&f.store, "Terminal ls")), vec![b.id.0]);
        assert_eq!(ids(&list(&f.store, "source")), vec![c.id.0]);
        // アプリ名は一覧のプレビューに混ざらない
        assert_eq!(f.store.summary(a.id).unwrap().preview_text, "hello world");

        // 別のアプリから再コピーすると、検索対象のアプリ名も置き換わる
        f.store
            .insert_at(
                &NewClipInput::text("hello world").with_source_app("Kitty"),
                4,
            )
            .unwrap();
        assert_eq!(ids(&list(&f.store, "kitty")), vec![a.id.0]);
        assert!(list(&f.store, "firefox").is_empty());
        assert_eq!(ids(&list(&f.store, "hello")), vec![a.id.0]);

        // アプリ名が無かった項目にも、再コピー時のアプリ名が付く
        f.store
            .insert_at(&NewClipInput::text("no source").with_source_app("Gedit"), 5)
            .unwrap();
        assert_eq!(ids(&list(&f.store, "gedit")), vec![c.id.0]);
        assert_eq!(ids(&list(&f.store, "no source")), vec![c.id.0]);
    }

    #[test]
    fn many_short_terms_are_all_applied() {
        let mut f = fixture();
        let hit = f
            .store
            .insert_at(&NewClipInput::text("a b c d e"), 1)
            .unwrap();
        f.store
            .insert_at(&NewClipInput::text("a b c d"), 2)
            .unwrap();
        for _ in 0..3 {
            assert_eq!(ids(&list(&f.store, "a b c d e")), vec![hit.id.0]);
        }
        assert_eq!(ids(&list(&f.store, "a b c")).len(), 2);
    }
}
