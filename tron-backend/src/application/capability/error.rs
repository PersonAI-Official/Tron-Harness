use axum::http::StatusCode;

pub struct ApplicationErrorDescriptor {
    pub code: &'static str,
    pub message_key: &'static str,
}

pub const PACK_CONFIG_NOT_FOUND: ApplicationErrorDescriptor = ApplicationErrorDescriptor {
    code: "101038013",
    message_key: "tron.capability.pack_config_not_found",
};

pub const PACK_NOT_CONFIGURABLE: ApplicationErrorDescriptor = ApplicationErrorDescriptor {
    code: "101038014",
    message_key: "tron.capability.pack_not_configurable",
};

pub const PACK_CONFIG_INVALID: ApplicationErrorDescriptor = ApplicationErrorDescriptor {
    code: "101038015",
    message_key: "tron.capability.pack_config_invalid",
};

pub const PACK_CONFIG_SAVE_FAILED: ApplicationErrorDescriptor = ApplicationErrorDescriptor {
    code: "101038016",
    message_key: "tron.capability.pack_config_save_failed",
};

pub const EXTENSION_IMPL_NOT_FOUND: ApplicationErrorDescriptor = ApplicationErrorDescriptor {
    code: "101038017",
    message_key: "tron.capability.extension_impl_not_found",
};

pub const EXTENSION_IMPL_REQUIRED: ApplicationErrorDescriptor = ApplicationErrorDescriptor {
    code: "101038018",
    message_key: "tron.capability.extension_impl_required",
};

pub const EXTENSION_IMPL_PACK_DISABLED: ApplicationErrorDescriptor = ApplicationErrorDescriptor {
    code: "101038019",
    message_key: "tron.capability.extension_impl_pack_disabled",
};

#[derive(Debug, Clone)]
pub enum CapabilityCenterError {
    InvalidRequest(tron_i18n::Message),
    PackUnavailable,
    ReleaseUnavailable,
    RemoteFailed(String),
    IntegrityMismatch(String),
    StorageFailed,
}

impl std::fmt::Display for CapabilityCenterError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRequest(message) => formatter.write_str(message.key()),
            Self::PackUnavailable => {
                formatter.write_str("Capability pack was withdrawn or does not exist")
            }
            Self::ReleaseUnavailable => {
                formatter.write_str("Capability release was withdrawn or does not exist")
            }
            Self::RemoteFailed(detail) => write!(formatter, "Remote registry failed: {detail}"),
            Self::IntegrityMismatch(detail) => {
                write!(formatter, "Capability integrity check failed: {detail}")
            }
            Self::StorageFailed => formatter.write_str("Capability center storage failed"),
        }
    }
}

impl std::error::Error for CapabilityCenterError {}

impl CapabilityCenterError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::InvalidRequest(_) => StatusCode::BAD_REQUEST,
            Self::PackUnavailable | Self::ReleaseUnavailable => StatusCode::NOT_FOUND,
            Self::RemoteFailed(_) | Self::IntegrityMismatch(_) => StatusCode::BAD_GATEWAY,
            Self::StorageFailed => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn error_code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "101038006",
            Self::ReleaseUnavailable => "101038004",
            Self::PackUnavailable => "101038005",
            Self::RemoteFailed(_) => "101038007",
            Self::IntegrityMismatch(_) => "101038008",
            Self::StorageFailed => "101038009",
        }
    }

    pub fn localized_message(&self, locale: &str) -> String {
        match self {
            Self::InvalidRequest(message) => message.render(locale),
            Self::PackUnavailable => {
                tron_i18n::translate(locale, "tron.capability.pack_unavailable").into_owned()
            }
            Self::ReleaseUnavailable => {
                tron_i18n::translate(locale, "tron.capability.release_unavailable").into_owned()
            }
            Self::RemoteFailed(detail) => tron_i18n::Message::new("capabilities.center.remote_failed")
                .arg("detail", detail.clone())
                .render(locale),
            Self::IntegrityMismatch(detail) => {
                tron_i18n::Message::new("capabilities.center.integrity_failed")
                    .arg("detail", detail.clone())
                    .render(locale)
            }
            Self::StorageFailed => {
                tron_i18n::translate(locale, "capabilities.center.storage_failed").into_owned()
            }
        }
    }
}
