//! Server-side route → capability permission classification.
//!
//! This is the authoritative mirror of the route map implemented in
//! `Tron/tron-frontend/src/domain/capability-ui/bridgeProxy.ts`. A request that
//! carries a capability pack identity (`X-Tron-Capability-Pack`) is only
//! allowed through when the derived permission is declared by the pack's
//! `tron/surfaces.json` and, for `host.*` permissions, explicitly granted by
//! the user.
//!
//! The table below is the single source of truth for the server: adding a new
//! route is a data change (append a [`RoutePermissionRule`] row), never a new
//! `if`/`match` branch. Evaluation is ordered: the first row whose path
//! matcher and method restriction match decides the route, and the trailing
//! [`RoutePathMatcher::Any`] row denies everything unclassified.
//!
//! Keep the two tables in sync: the frontend map stops a well-behaved bridge
//! from sending disallowed requests, while this module is the security
//! boundary that cannot be bypassed by a forged `fetch`.

/// Request header carrying the calling capability pack identity.
pub const CAPABILITY_PACK_HEADER: &str = "x-tron-capability-pack";
/// PersonAI namespace override header; host-only and never allowed on a
/// capability-originated request (R2-P0-3).
pub const ASSISTANT_CODE_HEADER: &str = "x-assistant-code";
/// Request header proving the request comes from the host interface for a
/// host-only operation.
pub const HOST_OPERATION_HEADER: &str = "x-tron-host-operation";
/// Value required on `PUT /api/v1/capabilities/packs/{id}/permissions`. A
/// capability pack must never be able to grant itself permissions silently.
pub const HOST_OPERATION_CAPABILITY_PERMISSIONS: &str = "capability-permissions";
/// Protocol error code returned when a capability-originated request lacks a
/// declared/granted permission, targets an unclassified route, or tries a
/// host-only operation.
pub const CAPABILITY_PERMISSION_REQUIRED_CODE: &str = "CAPABILITY_PERMISSION_REQUIRED";

/// Permission that gates creating a `PACK_PAGE` session and using chat APIs.
pub const HOST_CHAT_RUN: &str = "host.chat.run";

/// Classification result for one `(method, pathname)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityRouteDecision {
    /// The route belongs to the calling pack itself and the handler enforces
    /// the fine-grained declaration/grant checks. Only the four own-pack
    /// capability subresources (tools list/invoke, backend-call, events) are
    /// self-enforced; everything else under `/api/v1/capabilities/*` is
    /// `Denied` for capability-originated requests.
    SelfEnforced,
    /// The caller must hold this permission (declared, and granted for
    /// `host.*`).
    Required(&'static str),
    /// No rule allows the route: capability-originated requests are rejected.
    Denied,
}

/// How a [`RoutePermissionRule`] matches an already-normalized pathname.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutePathMatcher {
    /// The whole pathname must equal this value.
    Exact(&'static str),
    /// The pathname equals this prefix, or continues below it on a `/` segment
    /// boundary (`/api/v1/tasks` matches `/api/v1/tasks` and `/api/v1/tasks/x`,
    /// but not `/api/v1/tasks-other`).
    Prefix(&'static str),
    /// Segment template where `{name}` matches exactly one non-empty path
    /// segment, e.g. `/api/v1/capabilities/packs/{pack}/tools/{tool}/invoke`.
    Template(&'static str),
    /// Fallback row matching every pathname; must stay last in the table.
    Any,
}

/// What a matching [`RoutePermissionRule`] decides for the request method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteRuleDecision {
    /// Reject capability-originated requests matching this row.
    Denied,
    /// Handler enforces declared/granted permissions; the guard only checks
    /// pack activity and the own-pack boundary.
    SelfEnforced,
    /// `GET`/`HEAD` require `read`; every other allowed method requires
    /// `write`. `POST` paths listed in the rule's `read_only_posts` count as
    /// reads.
    ReadWrite {
        read: &'static str,
        write: &'static str,
    },
    /// `GET`/`HEAD` require `permission`; every other method is denied.
    ReadOnly(&'static str),
    /// Every allowed method requires `permission`.
    Required(&'static str),
}

/// One row of the ordered capability route table.
#[derive(Debug)]
pub struct RoutePermissionRule {
    pub path_matcher: RoutePathMatcher,
    /// Methods this row applies to; an empty slice means every method.
    pub methods: &'static [&'static str],
    /// The row denies the request when the normalized pathname contains any of
    /// these fragments (e.g. privileged chat subroutes).
    pub deny_fragments: &'static [&'static str],
    /// Methods that are always denied when the row matches.
    pub denied_methods: &'static [&'static str],
    /// Exact `POST` pathnames that only need the `read` permission.
    pub read_only_posts: &'static [&'static str],
    pub decision: RouteRuleDecision,
}

/// Ordered, declarative capability route table (R2-P0-1 / OCP-H2).
///
/// Ordering contract: specific rows come before general rows; the last row is
/// the catch-all `Any → Denied` fallback. Paths are matched against the
/// strictly normalized pathname from [`normalize_capability_path`].
pub const ROUTE_RULES: &[RoutePermissionRule] = &[
    // ---------------------------------------------------------------------
    // Capability surface subresources: the ONLY self-enforced capability
    // routes, and only for the calling pack's own path. Each handler still
    // validates its declared permissions / pack ownership.
    // ---------------------------------------------------------------------
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Template("/api/v1/capabilities/packs/{pack}/tools"),
        methods: &["GET"],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::SelfEnforced,
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Template(
            "/api/v1/capabilities/packs/{pack}/tools/{tool}/invoke",
        ),
        methods: &["POST"],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::SelfEnforced,
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Template("/api/v1/capabilities/packs/{pack}/backend-call"),
        methods: &["POST"],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::SelfEnforced,
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Template("/api/v1/capabilities/packs/{pack}/events"),
        methods: &["GET"],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::SelfEnforced,
    },
    // ---------------------------------------------------------------------
    // Agent execution surfaces are chat capabilities, never read access.
    // Segment-bounded prefixes: `/api/v1/agents/runs/...` and
    // `/api/v1/agents/agui/...` require `host.chat.run`.
    // ---------------------------------------------------------------------
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/agents/runs"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Required(HOST_CHAT_RUN),
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/agents/agui"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Required(HOST_CHAT_RUN),
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/agents"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "agent.read",
            write: "host.agents.write",
        },
    },
    // ---------------------------------------------------------------------
    // Chat: broadly `host.chat.run`, except privileged interactions and
    // destructive deletes. `/archive` is intentionally allowed (user
    // decision): it is a chat write gated only by `host.chat.run`.
    // `/branch` is denied so a pack-originated request cannot fork sessions.
    // ---------------------------------------------------------------------
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/chats"),
        methods: &[],
        deny_fragments: &[
            "/sudo-inputs",
            "/plan/approve",
            "/elicitations",
            "/user-input-requests",
            "/answers",
            "/branch",
        ],
        denied_methods: &["DELETE"],
        read_only_posts: &[],
        decision: RouteRuleDecision::Required(HOST_CHAT_RUN),
    },
    // ---------------------------------------------------------------------
    // Tasks and task flows.
    // ---------------------------------------------------------------------
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/tasks"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "host.tasks.read",
            write: "host.tasks.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/task-flows"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadOnly("host.tasks.read"),
    },
    // ---------------------------------------------------------------------
    // Project / directory / resource / workspace families: read permission
    // covers GET/HEAD plus the explicit read-only POST query endpoints.
    // ---------------------------------------------------------------------
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/projects"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &["/api/v1/projects/list", "/api/v1/projects/get"],
        decision: RouteRuleDecision::ReadWrite {
            read: "host.projects.read",
            write: "host.projects.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/directories"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "host.directories.read",
            write: "host.directories.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/resources"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[
            "/api/v1/resources/page",
            "/api/v1/resources/get",
            "/api/v1/resources/download-binary",
        ],
        decision: RouteRuleDecision::ReadWrite {
            read: "host.resources.read",
            write: "host.resources.write",
        },
    },
    // Legacy workspace area and the live `/api/v1/admin/workspaces/*` API.
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/workspaces"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "host.workspaces.read",
            write: "host.workspaces.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/admin/workspaces"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "host.workspaces.read",
            write: "host.workspaces.write",
        },
    },
    // ---------------------------------------------------------------------
    // Agent configuration / knowledge / model families: reads are `agent.read`
    // unless explicitly marked `host.*`.
    // ---------------------------------------------------------------------
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/skills"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &["/api/v1/skills/search"],
        decision: RouteRuleDecision::ReadWrite {
            read: "agent.read",
            write: "host.skills.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/models"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "agent.read",
            write: "host.models.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/model-providers"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "agent.read",
            write: "host.models.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/prompts"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "agent.read",
            write: "host.prompts.write",
        },
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/mcp"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::ReadWrite {
            read: "agent.read",
            write: "host.mcp.write",
        },
    },
    // ---------------------------------------------------------------------
    // Host-only families that live on the same listeners. These rows are
    // explicit so the intent is readable; the trailing `Any` row would deny
    // them anyway. `/api/v1/capabilities/*` outside the four self-enforced
    // subresources is host management and is always denied for pack requests.
    // ---------------------------------------------------------------------
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/capabilities"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Denied,
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/admin"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Denied,
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/remote"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Denied,
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/profiles"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Denied,
    },
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Prefix("/api/v1/observability"),
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Denied,
    },
    // Default rule: everything not explicitly allowed is denied for
    // capability-originated requests (includes `/mcp/variables`).
    RoutePermissionRule {
        path_matcher: RoutePathMatcher::Any,
        methods: &[],
        deny_fragments: &[],
        denied_methods: &[],
        read_only_posts: &[],
        decision: RouteRuleDecision::Denied,
    },
];

fn is_read_method(method: &str) -> bool {
    method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD")
}

fn matcher_matches(matcher: RoutePathMatcher, pathname: &str) -> bool {
    match matcher {
        RoutePathMatcher::Exact(expected) => pathname == expected,
        RoutePathMatcher::Prefix(prefix) => {
            pathname == prefix
                || pathname
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        }
        RoutePathMatcher::Template(template) => {
            let mut expected = template.split('/');
            let mut actual = pathname.split('/');
            loop {
                match (expected.next(), actual.next()) {
                    (Some(part), Some(segment)) => {
                        let is_wildcard = part.starts_with('{') && part.ends_with('}');
                        if is_wildcard {
                            if segment.is_empty() {
                                return false;
                            }
                        } else if part != segment {
                            return false;
                        }
                    }
                    (None, None) => return true,
                    _ => return false,
                }
            }
        }
        RoutePathMatcher::Any => true,
    }
}

/// Evaluate one table row against a normalized `(method, pathname)` pair.
/// Returns `None` when the row does not apply (path or method restriction).
fn evaluate_rule(
    rule: &RoutePermissionRule,
    method: &str,
    pathname: &str,
) -> Option<CapabilityRouteDecision> {
    if !rule.methods.is_empty()
        && !rule
            .methods
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(method))
    {
        return None;
    }
    if !matcher_matches(rule.path_matcher, pathname) {
        return None;
    }
    if rule
        .denied_methods
        .iter()
        .any(|denied| denied.eq_ignore_ascii_case(method))
    {
        return Some(CapabilityRouteDecision::Denied);
    }
    if rule
        .deny_fragments
        .iter()
        .any(|fragment| pathname.contains(fragment))
    {
        return Some(CapabilityRouteDecision::Denied);
    }
    Some(match rule.decision {
        RouteRuleDecision::Denied => CapabilityRouteDecision::Denied,
        RouteRuleDecision::SelfEnforced => CapabilityRouteDecision::SelfEnforced,
        RouteRuleDecision::Required(permission) => CapabilityRouteDecision::Required(permission),
        RouteRuleDecision::ReadWrite { read, write } => {
            let read_only_post = method.eq_ignore_ascii_case("POST")
                && rule.read_only_posts.iter().any(|path| *path == pathname);
            if is_read_method(method) || read_only_post {
                CapabilityRouteDecision::Required(read)
            } else {
                CapabilityRouteDecision::Required(write)
            }
        }
        RouteRuleDecision::ReadOnly(permission) => {
            if is_read_method(method) {
                CapabilityRouteDecision::Required(permission)
            } else {
                CapabilityRouteDecision::Denied
            }
        }
    })
}

/// True when `(method, pathname)` is the host-only permissions update route:
/// `PUT /api/v1/capabilities/packs/{id}/permissions`.
pub fn requires_host_operation(method: &str, normalized_path: &str) -> bool {
    if !method.eq_ignore_ascii_case("PUT") {
        return false;
    }
    let Some(rest) = normalized_path.strip_prefix("/api/v1/") else {
        return false;
    };
    let segments: Vec<&str> = rest.split('/').collect();
    segments.len() == 4
        && segments[0] == "capabilities"
        && segments[1] == "packs"
        && !segments[2].is_empty()
        && segments[3] == "permissions"
}

/// Pack id named by an already-normalized pack-scoped capabilities path
/// (`/api/v1/capabilities/packs/{packId}/...`), if any.
///
/// Capability-originated requests may only reach their own pack; the bridge
/// enforces this too, and the guard applies the same boundary server-side so a
/// raw `fetch` cannot call another pack's tools / event stream.
pub fn capability_path_pack_id(normalized_path: &str) -> Option<&str> {
    let rest = normalized_path.strip_prefix("/api/v1/capabilities/packs/")?;
    rest.split('/').next().filter(|segment| !segment.is_empty())
}

/// True when a raw request pathname belongs to the guarded API surface, i.e.
/// `/api/v1/*` or `/mcp/*`. Derived from the raw path (before normalization)
/// so malformed API paths still reach the strict normalizer and are denied
/// instead of falling through to the static frontend catch-all. Non-API static
/// routes return `false` and are exempt from the guard.
pub fn is_capability_guard_scope(raw_path: &str) -> bool {
    let raw = raw_path.split(['?', '#']).next().unwrap_or("");
    let trimmed = raw.trim_start_matches('/');
    trimmed == "api/v1"
        || trimmed.starts_with("api/v1/")
        || trimmed == "mcp"
        || trimmed.starts_with("mcp/")
        // Malformed variants that still name the API surface: encoded path
        // separators (`/api/v1%2f...`) or an encoded prefix. They are rejected
        // by the strict normalizer instead of slipping past the guard.
        || trimmed.starts_with("api/v1%")
        || trimmed.starts_with("api%")
        || trimmed.starts_with("mcp%")
}

/// Health and readiness endpoints are exempt from the capability guard.
pub fn is_guard_exempt_path(normalized_path: &str) -> bool {
    matches!(normalized_path, "/api/v1/health" | "/api/v1/readiness")
}

fn decode_percent_encoded_path(pathname: &str) -> Option<String> {
    let bytes = pathname.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

/// Strict path normalization shared by the guard and the classifier.
///
/// Returns the normalized pathname (query/fragment stripped, single trailing
/// `/` trimmed) for a valid `/api/v1/...` or `/mcp/...` path, and `None` for
/// anything malformed or outside the guarded API surface:
///
/// * raw `%2f` / `%2F` / `%5c` / `%5C` (encoded path separators),
/// * raw or decoded backslash or control characters,
/// * `//` anywhere, or empty, `.` / `..` segments,
/// * invalid percent escapes or non-UTF-8 decoded bytes.
///
/// Both the security guard and [`classify_capability_route`] go through this
/// function, so a malformed path is denied regardless of how it is evaluated.
pub fn normalize_capability_path(raw: &str) -> Option<String> {
    let raw = raw.split(['?', '#']).next().unwrap_or("");
    if raw.is_empty() {
        return None;
    }
    if raw.contains('\\') || raw.chars().any(char::is_control) {
        return None;
    }
    let lowered = raw.to_ascii_lowercase();
    if lowered.contains("%2f") || lowered.contains("%5c") {
        return None;
    }
    let decoded = decode_percent_encoded_path(raw)?;
    if decoded.contains('\\') || decoded.chars().any(char::is_control) {
        return None;
    }
    if decoded.contains("//") {
        return None;
    }
    let path = decoded.trim_end_matches('/');
    if path.is_empty() || !path.starts_with('/') {
        return None;
    }
    if path[1..]
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return None;
    }
    let is_api_v1 = path == "/api/v1" || path.starts_with("/api/v1/");
    let is_mcp = path == "/mcp" || path.starts_with("/mcp/");
    if !is_api_v1 && !is_mcp {
        return None;
    }
    Some(path.to_owned())
}

/// Evaluate the declarative table against an already-normalized pathname.
/// This is the single generic evaluator used by the guard (after
/// [`normalize_capability_path`]).
pub fn classify_normalized_capability_route(
    method: &str,
    normalized_path: &str,
) -> CapabilityRouteDecision {
    ROUTE_RULES
        .iter()
        .find_map(|rule| evaluate_rule(rule, method, normalized_path))
        .unwrap_or(CapabilityRouteDecision::Denied)
}

/// Derive the capability permission required for `(method, pathname)`.
///
/// `read` means GET or HEAD. Query strings and fragments are ignored; the path
/// is strictly normalized first and malformed paths are `Denied`.
pub fn classify_capability_route(method: &str, pathname: &str) -> CapabilityRouteDecision {
    match normalize_capability_path(pathname) {
        Some(path) => classify_normalized_capability_route(method, &path),
        None => CapabilityRouteDecision::Denied,
    }
}

/// Convenience accessor for callers that only need the required permission
/// name. `None` covers both self-enforced capability endpoints and denied
/// routes; use [`classify_capability_route`] to distinguish them.
pub fn required_permission(method: &str, pathname: &str) -> Option<&'static str> {
    match classify_capability_route(method, pathname) {
        CapabilityRouteDecision::Required(permission) => Some(permission),
        _ => None,
    }
}
