//! Readers the DTOs decode with (`#[serde(deserialize_with = ...)]`), and the one a tolerant
//! enum decodes with.
//!
//! A DTO is a tolerant reader: [`null_default`] makes a `null` where the type has no `Option`
//! read as the field's default, the way a missing key already does. The number readers keep a
//! figure that makes no sense out of a document: a rate or a duration is neither negative nor
//! infinite. [`known_or_document`], next to them, is the rule a `Known`/`Other` enum reads by.
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// `null` reads as the default; any other value reads as `T`.
pub(crate) fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// `document` as a `T` when `T` writes it back unchanged, else `document` itself. A DTO that
/// carries a document it may not understand reads by this: its own layout, exactly, is the typed
/// form, and anything else — a word it does not know, a key it does not know, a value of the
/// wrong type, a key its own layout leaves out — stays the document it came as, which a client
/// hands on unchanged.
pub(crate) fn known_or_document<T: DeserializeOwned + Serialize>(
    document: Value,
) -> Result<T, Value> {
    match serde_json::from_value::<T>(document.clone()) {
        Ok(known) if serde_json::to_value(&known).ok().as_ref() == Some(&document) => Ok(known),
        _ => Err(document),
    }
}

/// A number that is at least zero. A negative figure (or one that is not finite) is an error:
/// the field it belongs to cannot be trusted, and neither can the record around it.
pub(crate) fn nonnegative_f64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let number = f64::deserialize(deserializer)?;
    if number.is_finite() && number >= 0.0 {
        Ok(number)
    } else {
        Err(D::Error::custom(format!(
            "{number} is not a non-negative number"
        )))
    }
}

/// [`nonnegative_f64`], or `null` for a figure the daemon could not measure.
pub(crate) fn nullable_nonnegative_f64<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f64>, D::Error> {
    #[derive(Deserialize)]
    struct Figure(#[serde(deserialize_with = "nonnegative_f64")] f64);
    Ok(Option::<Figure>::deserialize(deserializer)?.map(|Figure(number)| number))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Debug, Default, PartialEq, Deserialize)]
    #[serde(default)]
    struct Probe {
        #[serde(deserialize_with = "null_default")]
        word: String,
        #[serde(deserialize_with = "null_default")]
        count: u64,
        #[serde(deserialize_with = "nonnegative_f64")]
        seconds: f64,
        #[serde(deserialize_with = "nullable_nonnegative_f64")]
        rate: Option<f64>,
    }

    #[test]
    fn null_reads_as_the_default_and_a_missing_key_does_too() {
        let probe: Probe = serde_json::from_value(json!({"word": null, "count": null})).unwrap();
        assert_eq!(probe, Probe::default());
        let empty: Probe = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, Probe::default());
        let given: Probe =
            serde_json::from_value(json!({"word": "w", "count": 3, "seconds": 1.5, "rate": 2}))
                .unwrap();
        assert_eq!(
            given,
            Probe {
                word: "w".into(),
                count: 3,
                seconds: 1.5,
                rate: Some(2.0),
            }
        );
    }

    #[test]
    fn a_value_of_the_wrong_type_is_still_an_error() {
        assert!(serde_json::from_value::<Probe>(json!({"count": "many"})).is_err());
        assert!(serde_json::from_value::<Probe>(json!({"count": 1.5})).is_err());
    }

    #[test]
    fn a_negative_figure_is_an_error_and_a_null_rate_is_none() {
        assert!(serde_json::from_value::<Probe>(json!({"seconds": -0.1})).is_err());
        assert!(serde_json::from_value::<Probe>(json!({"rate": -1})).is_err());
        assert!(serde_json::from_value::<Probe>(json!({"seconds": "1"})).is_err());
        let probe: Probe = serde_json::from_value(json!({"seconds": 0, "rate": null})).unwrap();
        assert_eq!((probe.seconds, probe.rate), (0.0, None));
    }
}
