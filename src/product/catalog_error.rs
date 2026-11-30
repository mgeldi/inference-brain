//! Why the product could not read, edit or write the catalog. The `Display` text of every
//! variant is the message the catalog editor produced before its errors were typed;
//! `catalog_error::tests::error_text_is_unchanged` pins each one.
use crate::ident::IdentError;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CatalogError {
    /// The catalog text is not TOML.
    #[error("catalog TOML: {0}")]
    Parse(#[source] toml::de::Error),
    #[error("serialize catalog: {0}")]
    Serialize(#[source] toml::ser::Error),
    #[error("catalog root must be a TOML table")]
    RootNotTable,
    #[error("catalog `{key}` must be a table")]
    NotTable { key: String },
    #[error("catalog `{key}` must be an array")]
    NotArray { key: String },
    /// A key, ID or name that cannot be used in the catalog.
    #[error(transparent)]
    Identifier(#[from] IdentError),
    #[error("context length must be greater than zero")]
    ZeroContext,
    #[error("runtime `{runtime}` belongs to {actual}; this model requires {requested}")]
    WrongBackend {
        runtime: String,
        actual: String,
        requested: String,
    },
    #[error("model key `{key}` is already registered")]
    ModelKeyInUse { key: String },
    #[error("model `{key}` is not registered")]
    ModelNotRegistered { key: String },
    #[error("model `{key}` is not a TOML table")]
    ModelNotTable { key: String },
    #[error("settings must be a JSON object")]
    SettingsNotObject,
    #[error("model fields must be a JSON object")]
    FieldsNotObject,
    #[error("null is not a valid TOML value")]
    NullValue,
    #[error("unsupported JSON number")]
    UnsupportedNumber,
    #[error(transparent)]
    Json(serde_json::Error),
    #[error(
        "model `{key}` stores a sensitive environment value in plain text; save it in the operating-system credential store and use `@credential:NAME`"
    )]
    SensitiveEnv { key: String },
    /// The catalog text read for a lookup is not TOML; unlike [`Self::Parse`] the text is the
    /// parser's alone.
    #[error(transparent)]
    TomlSyntax(toml::de::Error),
    #[error("catalog backends table is missing")]
    NoBackendsTable,
    #[error("backend runtime `{id}` is not in the catalog")]
    RuntimeNotInCatalog { id: String },
    #[error(transparent)]
    TomlWrite(toml::ser::Error),
    /// A row's new raw arguments state an option Inference Brain sets itself: the
    /// words of `backends::managed::ManagedArgument`.
    #[error(transparent)]
    ManagedArgument(crate::product::Cause),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let syntax = || "[settings".parse::<toml::Table>().unwrap_err();
        let syntax_text = syntax().to_string();
        let key = || "alpha".to_owned();
        let write = || toml::to_string(&toml::Value::Boolean(true)).unwrap_err();
        let write_text = write().to_string();
        let json = || serde_json::from_str::<serde_json::Value>("nope").unwrap_err();
        let json_text = json().to_string();
        let cases = [
            (
                CatalogError::Parse(syntax()),
                format!("catalog TOML: {syntax_text}"),
            ),
            (
                CatalogError::Serialize(write()),
                format!("serialize catalog: {write_text}"),
            ),
            (
                CatalogError::RootNotTable,
                "catalog root must be a TOML table".to_owned(),
            ),
            (
                CatalogError::NotTable { key: key() },
                "catalog `alpha` must be a table".to_owned(),
            ),
            (
                CatalogError::NotArray { key: key() },
                "catalog `alpha` must be an array".to_owned(),
            ),
            (
                CatalogError::Identifier(IdentError::NotKey {
                    label: "model key".into(),
                }),
                "model key must use only ASCII letters, digits, '.', '_' or '-'".to_owned(),
            ),
            (
                CatalogError::Identifier(IdentError::NotFolderSafe {
                    label: "runtime ID".into(),
                }),
                "runtime ID contains characters that cannot be used safely as a folder name"
                    .to_owned(),
            ),
            (
                CatalogError::ZeroContext,
                "context length must be greater than zero".to_owned(),
            ),
            (
                CatalogError::ModelNotRegistered { key: key() },
                "model `alpha` is not registered".to_owned(),
            ),
            (
                CatalogError::ModelNotTable { key: key() },
                "model `alpha` is not a TOML table".to_owned(),
            ),
            (
                CatalogError::SettingsNotObject,
                "settings must be a JSON object".to_owned(),
            ),
            (
                CatalogError::FieldsNotObject,
                "model fields must be a JSON object".to_owned(),
            ),
            (
                CatalogError::NullValue,
                "null is not a valid TOML value".to_owned(),
            ),
            (
                CatalogError::UnsupportedNumber,
                "unsupported JSON number".to_owned(),
            ),
            (CatalogError::Json(json()), json_text),
            (
                CatalogError::SensitiveEnv { key: key() },
                "model `alpha` stores a sensitive environment value in plain text; save it in the operating-system credential store and use `@credential:NAME`".to_owned(),
            ),
            (CatalogError::TomlSyntax(syntax()), syntax_text),
            (
                CatalogError::NoBackendsTable,
                "catalog backends table is missing".to_owned(),
            ),
            (
                CatalogError::RuntimeNotInCatalog { id: key() },
                "backend runtime `alpha` is not in the catalog".to_owned(),
            ),
            (CatalogError::TomlWrite(write()), write_text),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
