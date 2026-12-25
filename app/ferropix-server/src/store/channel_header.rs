// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The headers a subscriber asks each ITI-93 message to carry (FHIR R4
//! `Subscription.channel.header`).
//!
//! One may hold the credential of the subscriber's own endpoint, though PMIR
//! 1.6.0 §2:3.94.5 has no credential travel in a subscription. So their values
//! are sealed at rest under the store's key, bound to the subscription, and no
//! answer shows one: a read names the headers alone. FHIR R4 does not say what a
//! server answers here, so this is our own design.

use std::fmt;

use fhir_types::r4::subscription::Subscription;
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::store::seal::{SealError, Sealer};
use crate::store::{Store, StoreError};

/// The headers of one subscription, in the order written.
///
/// `Debug` shows how many there are and none of them.
#[derive(Clone, Default)]
pub struct Headers(Vec<SecretString>);

impl fmt::Debug for Headers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Headers(*** {} headers)", self.0.len())
    }
}

/// A header with no value the Registry can send.
///
/// It is no `name: value` field, or it names a header whose value the Registry
/// does not hold for this endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoValue;

/// The headers of a subscription as they are stored: sealed, with the id of the
/// key; `None` when there are none.
pub type Stored = Option<(Vec<u8>, Vec<u8>)>;

impl Headers {
    /// Takes the headers out of `resource`, which holds none afterwards.
    #[must_use]
    pub fn taken(resource: &mut Subscription) -> Self {
        Self(
            std::mem::take(&mut resource.channel.header)
                .into_iter()
                .map(|header| SecretString::from(header.value.unwrap_or_default()))
                .collect(),
        )
    }

    /// The headers as a message carries them, each marked sensitive.
    ///
    /// # Errors
    /// Returns [`NoValue`] when one is no `name: value` field.
    pub fn fields(&self) -> Result<http::HeaderMap, NoValue> {
        let mut map = http::HeaderMap::new();
        for header in &self.0 {
            let (name, value) = field(header).ok_or(NoValue)?;
            map.append(name, value);
        }
        Ok(map)
    }

    /// The names of the headers, as written. One that is no `name: value` field
    /// is left out, since its whole text may be the credential.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.0
            .iter()
            .filter(|header| field(header).is_some())
            .filter_map(|header| header.expose_secret().split_once(':'))
            .map(|(name, _)| name.trim().to_owned())
            .collect()
    }

    /// These headers with the value from `held` for each that states its name
    /// alone, as a subscriber writes back what it read.
    ///
    /// # Errors
    /// Returns [`NoValue`] when one is no `name: value` field and `held` has
    /// none of its name.
    pub fn settled(self, held: &Self) -> Result<Self, NoValue> {
        let mut settled = Vec::with_capacity(self.0.len());
        // Two of one name written back keep both values, in their order.
        let mut spent = vec![false; held.0.len()];
        for header in self.0 {
            if field(&header).is_some() {
                settled.push(header);
                continue;
            }
            let name = header.expose_secret().trim();
            let kept = held.0.iter().zip(&mut spent).find(|(kept, spent)| {
                !**spent
                    && field(kept).is_some_and(|(held, _)| held.as_str().eq_ignore_ascii_case(name))
            });
            let (kept, spent) = kept.ok_or(NoValue)?;
            *spent = true;
            settled.push(kept.clone());
        }
        Ok(Self(settled))
    }

    /// Whether who states these headers shows that it made the subscription that
    /// holds `held`: they are exactly those, compared in constant time, and one of
    /// them has a value. A subscription with no header value proves nothing.
    #[must_use]
    pub fn prove(&self, held: &Self) -> bool {
        let valued = held
            .0
            .iter()
            .any(|header| field(header).is_some_and(|(_, value)| !value.is_empty()));
        valued && self.same(held)
    }

    /// Whether `other` states exactly these headers, compared in constant time.
    fn same(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().zip(&other.0).fold(true, |same, (a, b)| {
                let (a, b) = (a.expose_secret().as_bytes(), b.expose_secret().as_bytes());
                aws_lc_rs::constant_time::verify_slices_are_equal(a, b).is_ok() && same
            })
    }

    /// The headers sealed under `keys` for the subscription `id`.
    ///
    /// # Errors
    /// Returns [`StoreError::Seal`] when the seal fails.
    pub fn sealed(&self, keys: &Sealer, id: Uuid) -> Result<Stored, StoreError> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let texts: Vec<&str> = self.0.iter().map(ExposeSecret::expose_secret).collect();
        let plain = SecretString::from(
            serde_json::to_string(&texts).map_err(|_unwritable| SealError::Malformed)?,
        );
        let sealed = keys.seal(id, plain.expose_secret().as_bytes())?;
        Ok(Some((sealed, keys.key_id().as_bytes().to_vec())))
    }

    /// Opens the headers of the subscription `id` that `sealed` holds.
    ///
    /// # Errors
    /// Returns [`StoreError::Seal`] when they do not open under the key of    /// `keys`.
    pub fn opened(keys: &Sealer, id: Uuid, sealed: Option<&[u8]>) -> Result<Self, StoreError> {
        let Some(sealed) = sealed else {
            return Ok(Self::default());
        };
        let plain = keys.open_bytes(id, sealed)?;
        let texts: Vec<String> = serde_json::from_slice(plain.expose_secret())
            .map_err(|_unreadable| SealError::Malformed)?;
        Ok(Self(texts.into_iter().map(SecretString::from).collect()))
    }
}

/// The name and the value `header` states, `None` when it is no `name: value`
/// field.
fn field(header: &SecretString) -> Option<(http::HeaderName, http::HeaderValue)> {
    let (name, value) = header.expose_secret().split_once(':')?;
    let name = http::HeaderName::from_bytes(name.trim().as_bytes()).ok()?;
    let mut value = http::HeaderValue::from_str(value.trim()).ok()?;
    value.set_sensitive(true);
    Some((name, value))
}

/// Seals the headers that stand in the clear in a subscription, and returns how
/// many subscriptions held some.
///
/// Those of a deleted subscription are dropped: nothing is sent to it again.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails and
/// [`StoreError::Seal`] when a seal does.
pub async fn seal_plain(store: &Store) -> Result<usize, StoreError> {
    type Row = (Uuid, bool, sqlx::types::Json<Vec<Option<String>>>);
    let mut transaction = store.pool().begin().await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, deleted_at IS NOT NULL, resource #> '{channel,header}' FROM pix.subscription
         WHERE resource #> '{channel,header}' IS NOT NULL ORDER BY id FOR UPDATE",
    )
    .fetch_all(&mut *transaction)
    .await?;
    let held = rows.len();
    for (id, deleted, headers) in rows {
        let headers = if deleted {
            Headers::default()
        } else {
            let texts = headers.0.into_iter().map(Option::unwrap_or_default);
            Headers(texts.map(SecretString::from).collect())
        };
        let (sealed, key) = headers.sealed(store.sealer(), id)?.unzip();
        sqlx::query(
            "UPDATE pix.subscription
             SET resource = resource #- '{channel,header}' #- '{channel,_header}',
                 headers_sealed = $2, key_id = $3
             WHERE id = $1",
        )
        .bind(id)
        .bind(sealed)
        .bind(key)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    if held > 0 {
        tracing::info!(
            subscriptions = held,
            "the headers of the subscriptions are sealed"
        );
    }
    Ok(held)
}

/// Rewrites the headers sealed under `old` under `new`, in the transaction of
/// `connection`, and returns of how many subscriptions.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails and
/// [`StoreError::Seal`] when headers do not open under `old`.
pub async fn reseal(
    connection: &mut PgConnection,
    old: &Sealer,
    new: &Sealer,
) -> Result<usize, StoreError> {
    let rows: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT id, headers_sealed FROM pix.subscription WHERE key_id = $1 ORDER BY id FOR UPDATE",
    )
    .bind(old.key_id().as_bytes().as_slice())
    .fetch_all(&mut *connection)
    .await?;
    let rewritten = rows.len();
    for (id, sealed) in rows {
        let (sealed, key) = Headers::opened(old, id, Some(&sealed))?
            .sealed(new, id)?
            .unzip();
        sqlx::query("UPDATE pix.subscription SET headers_sealed = $2, key_id = $3 WHERE id = $1")
            .bind(id)
            .bind(sealed)
            .bind(key)
            .execute(&mut *connection)
            .await?;
    }
    Ok(rewritten)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The headers `texts` state.
    fn headers(texts: &[&str]) -> Headers {
        Headers(texts.iter().map(|text| SecretString::from(*text)).collect())
    }

    #[test]
    fn a_read_names_each_header_and_never_a_text_that_is_no_field() {
        let held = headers(&["Authorization: Bearer s3cret", "X-Route : 7", "s3cret"]);
        assert_eq!(vec!["Authorization", "X-Route"], held.names());
        assert_eq!("Headers(*** 3 headers)", format!("{held:?}"));
    }

    #[test]
    fn a_header_written_back_by_its_name_keeps_its_value() {
        let held = headers(&["Authorization: Bearer s3cret", "X-Route: 7", "X-Route: 8"]);
        let back = headers(&["authorization", "X-Route", "X-Route"]);
        assert!(held.same(&back.settled(&held).expect("each is held")));
        let changed = headers(&["Authorization: Bearer other"]);
        assert!(changed.same(&changed.clone().settled(&held).expect("it states its value")));
    }

    #[test]
    fn a_name_the_registry_holds_no_value_for_is_refused() {
        let held = headers(&["X-Route: 7"]);
        for text in ["Authorization", "", "s3cret"] {
            let settled = headers(&[text]).settled(&held);
            assert!(matches!(settled, Err(NoValue)), "{text:?}");
        }
        let twice = headers(&["X-Route", "X-Route"]).settled(&held);
        assert!(matches!(twice, Err(NoValue)), "one value is kept once");
    }

    #[test]
    fn only_the_same_headers_with_a_value_prove_a_claim() {
        let held = headers(&["Authorization: Bearer s3cret", "X-Route: 7"]);
        assert!(held.prove(&held.clone()));
        for other in [
            headers(&["Authorization: Bearer s3cres", "X-Route: 7"]),
            headers(&["X-Route: 7", "Authorization: Bearer s3cret"]),
            headers(&["Authorization: Bearer s3cret"]),
            headers(&["Authorization", "X-Route"]),
            Headers::default(),
        ] {
            assert!(!other.prove(&held), "other headers prove nothing");
        }
        for bare in [Headers::default(), headers(&["X-Route:"])] {
            assert!(!bare.prove(&bare.clone()), "no value proves nothing");
        }
    }
}
