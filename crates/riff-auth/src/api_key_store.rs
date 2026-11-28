use anyhow::Result;

use crate::token_store::TokenStore;

const SPICY_LYRICS_ATTRS: &[(&str, &str)] = &[("riff-spicy-lyrics-key", "yes")];
const SPICY_LYRICS_LABEL: &str = "Riff Spicy Lyrics API Key";

/// The Spicy Lyrics developer key, kept in the Secret Service next to the
/// Spotify credentials so it never lands in a config file or the repository.
pub struct SpicyLyricsKeyStore;

impl SpicyLyricsKeyStore {
    pub async fn get() -> Result<Option<String>> {
        let keyring = TokenStore::keyring().await?;
        let items = keyring.search_items(&SPICY_LYRICS_ATTRS).await?;
        let Some(item) = items.first() else {
            return Ok(None);
        };
        let secret = item.secret().await?;
        Ok(Some(String::from_utf8(secret.as_bytes().to_vec())?).filter(|k| !k.is_empty()))
    }

    pub async fn set(key: &str) -> Result<()> {
        TokenStore::keyring()
            .await?
            .create_item(SPICY_LYRICS_LABEL, &SPICY_LYRICS_ATTRS, key.as_bytes(), true)
            .await?;
        Ok(())
    }

    pub async fn clear() -> Result<()> {
        let keyring = TokenStore::keyring().await?;
        for item in keyring.search_items(&SPICY_LYRICS_ATTRS).await? {
            item.delete().await?;
        }
        Ok(())
    }
}
