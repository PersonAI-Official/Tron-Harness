//! Typed kinds of capability-pack-owned resources.
//!
//! The kind is persisted in `capability_resource_ownership.resource_kind` and
//! drives registration, reconciliation and uninstall cleanup. Keeping it as an
//! enum makes every lifecycle branch exhaustive: adding a new resource kind is
//! a compile error until registration and cleanup are both handled.

use std::fmt;
use std::str::FromStr;

/// One kind of resource a capability pack can own on the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapabilityResourceKind {
    /// A skill projected from a pack into the profile skill registry.
    Skill,
    /// A tool (manifest-declared or runtime-discovered) owned by a pack.
    Tool,
    /// A platform MCP server declared by a pack.
    Mcp,
    /// A platform internal agent declared by a pack (`tron/agents.json`).
    Agent,
}

impl CapabilityResourceKind {
    /// Every kind, in a stable order suitable for iteration / diagnostics.
    pub const ALL: [Self; 4] = [Self::Skill, Self::Tool, Self::Mcp, Self::Agent];

    /// The persisted wire value stored in `resource_kind`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Tool => "tool",
            Self::Mcp => "mcp",
            Self::Agent => "agent",
        }
    }

    /// Parse a persisted wire value; `None` for unknown kinds.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

impl fmt::Display for CapabilityResourceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for CapabilityResourceKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value).ok_or_else(|| {
            format!(
                "unknown capability resource kind `{value}` (expected one of: {})",
                Self::ALL
                    .iter()
                    .map(|kind| kind.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
    }
}
