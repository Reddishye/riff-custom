//! Authentication for Riff.
//!
//! Owns everything related to obtaining and persisting credentials:
//! the OAuth2 authorization-code (PKCE) flow ([`oauth2`]) and the secure
//! credential store backed by the Secret Service ([`token_store`]).

#[macro_use]
extern crate log;

mod api_key_store;
mod credentials;
mod oauth2;
mod player_key;
mod session_tokens;
mod token_store;

pub use api_key_store::SpicyLyricsKeyStore;
pub use credentials::Credentials;
pub use oauth2::{
    AuthcodeChallenge, LoginCredentials, OAuthError, RiffOauthClient, SESSION_CLIENT_ID,
};
pub use player_key::PlayerKey;
pub use session_tokens::SessionTokens;
pub use token_store::TokenStore;
