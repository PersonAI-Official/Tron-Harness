//! External accounts: OAuth2 connections owned by the user, their encrypted
//! credentials and the broker that hands short-lived tokens to capability
//! packs during Agent runs.
mod broker;
mod registry;
mod repository;
mod service;

pub use broker::*;
pub use registry::*;
pub use repository::*;
pub use service::*;

pub(crate) use service::{
    MAX_REQUESTED_SCOPES, is_valid_oauth_scope_token, normalize_requested_scopes,
};
