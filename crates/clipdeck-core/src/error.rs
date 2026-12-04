use std::path::PathBuf;

use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("SQLite の操作に失敗しました: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("画像の処理に失敗しました: {0}")]
    Image(#[from] image::ImageError),

    #[error("JSON の変換に失敗しました: {0}")]
    Json(#[from] serde_json::Error),

    #[error("設定ファイル {path} を解析できません: {source}")]
    ConfigParse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error("設定を TOML へ変換できません: {0}")]
    ConfigSerialize(#[from] toml::ser::Error),

    #[error("環境変数 {0} も HOME も設定されていないため、保存先を決定できません")]
    MissingBaseDir(&'static str),

    #[error("項目 {0} が見つかりません")]
    NotFound(i64),

    #[error("blob {0} が見つかりません")]
    BlobMissing(String),

    #[error("フレームサイズ {size} バイトが上限 {max} バイトを超えています")]
    FrameTooLarge { size: usize, max: usize },

    #[error("接続が切断されました")]
    Disconnected,

    #[error("不正な入力です: {0}")]
    InvalidInput(String),
}

impl Error {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

/// `std::io::Result` に文脈を付けて [`Error::Io`] へ変換する
pub trait IoContext<T> {
    fn io_context(self, context: impl FnOnce() -> String) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn io_context(self, context: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|source| Error::io(context(), source))
    }
}
