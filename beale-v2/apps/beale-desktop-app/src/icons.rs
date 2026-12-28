// Lucide v0.554.0 geometry is used under the ISC and Feather MIT licenses;
// beale-prefixed icons use custom geometry.
// See LUCIDE-LICENSE in this directory.
use rune::Icon;

pub(crate) static HEXAGON_FILLED: Icon = Icon {
    name: "beale-hexagon-filled",
    view: 24.0,
    body: r#"<path d="M12 0 22.392 6v12L12 24 1.608 18V6Z" fill="currentColor"/>"#,
};

pub(crate) static HOME: Icon = Icon {
    name: "lucide-house",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 10a2 2 0 0 1 .709-1.528l7-6a2 2 0 0 1 2.582 0l7 6A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#,
};

pub(crate) static HOME_FILLED: Icon = Icon {
    name: "beale-house-filled",
    view: 24.0,
    body: r#"<path fill="currentColor" fill-rule="evenodd" d="M12 2a2 2 0 0 0-1.3.48l-7 6A2 2 0 0 0 3 10v9a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-9a2 2 0 0 0-.7-1.52l-7-6A2 2 0 0 0 12 2Zm-2 19v-7h4v7z"/>"#,
};

pub(crate) static NEW_RESEARCH: Icon = Icon {
    name: "lucide-square-pen",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M18.37 3.63a2.12 2.12 0 0 1 3 3L12 16l-4 1 1-4Z"/>"#,
};

pub(crate) static QUICK_CHAT: Icon = Icon {
    name: "lucide-zap",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m13 2-3 8h9l-8 12 3-9H5z"/>"#,
};

pub(crate) static CHAT_BUBBLE: Icon = Icon {
    name: "lucide-message-circle",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M7.9 20A9 9 0 1 0 4 16.1L2 22Z"/>"#,
};

pub(crate) static SEARCH: Icon = Icon {
    name: "lucide-search",
    view: 24.0,
    body: r#"<circle fill="none" stroke="currentColor" stroke-width="2" cx="11" cy="11" r="8"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="m21 21-4.35-4.35"/>"#,
};

pub(crate) static FILTER: Icon = Icon {
    name: "beale-filter",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4 5h16l-6.5 7.5V19l-3 1v-7.5z"/>"#,
};

pub(crate) static PLUS: Icon = Icon {
    name: "lucide-plus",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 5v14M5 12h14"/>"#,
};

pub(crate) static COPY: Icon = Icon {
    name: "lucide-copy",
    view: 24.0,
    body: r#"<rect x="8" y="8" width="13" height="13" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M16 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h3" fill="none" stroke="currentColor" stroke-width="2"/>"#,
};

pub(crate) static MENU: Icon = Icon {
    name: "lucide-menu",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M4 6h16M4 12h16M4 18h16"/>"#,
};

pub(crate) static INFO: Icon = Icon {
    name: "lucide-info",
    view: 24.0,
    body: r#"<circle fill="none" stroke="currentColor" stroke-width="2" cx="12" cy="12" r="10"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 16v-4m0-4h.01"/>"#,
};

pub(crate) static FINDINGS: Icon = Icon {
    name: "lucide-clipboard-list",
    view: 24.0,
    body: r#"<rect x="5" y="4" width="14" height="18" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M9 4.5V3a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v1.5M9 10h6M9 14h6M9 18h4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
};

pub(crate) static PEN: Icon = Icon {
    name: "lucide-pen",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12.862 3.487a2.096 2.096 0 0 1 2.96 0l4.691 4.691a2.096 2.096 0 0 1 0 2.96L10.5 21.15 4 22l.85-6.5Z"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m13.5 5.81 4.69 4.69"/>"#,
};

pub(crate) static TRASH: Icon = Icon {
    name: "lucide-trash-2",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 6h18"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m19 6-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M10 11v6M14 11v6"/>"#,
};

pub(crate) static FOLDER_OPEN: Icon = Icon {
    name: "lucide-folder-open",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6A2 2 0 0 1 18.46 20H4.6a2 2 0 0 1-1.94-2.5l.39-1.5"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 16V4a2 2 0 0 1 2-2h4.5a2 2 0 0 1 1.6.8L12 5h6a2 2 0 0 1 2 2v3"/>"#,
};

pub(crate) static AUTOMATIONS: Icon = Icon {
    name: "lucide-calendar-clock",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M16 14v2.2l1.6 1"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M16 2v4"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M21 7.5V6a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h3.5"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 10h5"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M8 2v4"/><circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="16" cy="16" r="6"/>"#,
};

pub(crate) static AUTOMATIONS_FILLED: Icon = Icon {
    name: "beale-calendar-clock-filled",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M8 2a1 1 0 0 1 1 1v1h6V3a1 1 0 1 1 2 0v1h2a3 3 0 0 1 3 3v4h-2V9H4v10a1 1 0 0 0 1 1h4v2H5a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3h2V3a1 1 0 0 1 1-1Z"/><path fill="currentColor" fill-rule="evenodd" d="M16 10a6 6 0 1 1 0 12 6 6 0 0 1 0-12Zm0 2a4 4 0 1 0 0 8 4 4 0 0 0 0-8Z"/><path fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" d="M16 13.4v2.8l1.7 1"/>"#,
};

pub(crate) static AUTOMATION_ACTIVE: Icon = Icon {
    name: "beale-automation-active",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 12h5l3-7 4 14 3-7h5"/>"#,
};

pub(crate) static TRACKING: Icon = Icon {
    name: "beale-tracking",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 3v18h18M6 16l4-5 4 3 5-8"/><circle cx="19" cy="6" r="1.5" fill="currentColor"/>"#,
};

pub(crate) static TRACKING_FILLED: Icon = Icon {
    name: "beale-tracking-filled",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M3 3a1 1 0 0 1 1 1v15h17a1 1 0 1 1 0 2H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1Zm3 13 4-5 4 3 5-8 1.5 1.3-5.8 9.3-4.4-3.3-2.8 3.5Z"/>"#,
};

pub(crate) static TARGET: Icon = Icon {
    name: "lucide-target",
    view: 24.0,
    body: r#"<circle fill="none" stroke="currentColor" stroke-width="2" cx="12" cy="12" r="10"/><circle fill="none" stroke="currentColor" stroke-width="2" cx="12" cy="12" r="6"/><circle fill="none" stroke="currentColor" stroke-width="2" cx="12" cy="12" r="2"/>"#,
};

pub(crate) static WORKSPACE_SURFACES: Icon = Icon {
    name: "lucide-network",
    view: 24.0,
    body: r#"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" x="16" y="16" width="6" height="6" rx="1"/><rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" x="2" y="16" width="6" height="6" rx="1"/><rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" x="9" y="2" width="6" height="6" rx="1"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3M12 12V8"/>"#,
};

pub(crate) static EVIDENCE: Icon = Icon {
    name: "lucide-paperclip",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551"/>"#,
};

pub(crate) static FLEET: Icon = Icon {
    name: "lucide-server",
    view: 24.0,
    body: r#"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="20" height="8" x="2" y="2" rx="2" ry="2"/><rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="20" height="8" x="2" y="14" rx="2" ry="2"/><line fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" x1="6" x2="6.01" y1="6" y2="6"/><line fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" x1="6" x2="6.01" y1="18" y2="18"/>"#,
};

pub(crate) static HIVE: Icon = Icon {
    name: "beale-hive",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" d="m12 2 4 2.4v4.8l-4 2.4-4-2.4V4.4L12 2Zm-4 8.4 4 2.4v4.8L8 20l-4-2.4v-4.8l4-2.4Zm8 0 4 2.4v4.8L16 20l-4-2.4v-4.8l4-2.4Z"/>"#,
};

pub(crate) static FLEET_BROWSER: Icon = Icon {
    name: "lucide-globe",
    view: 24.0,
    body: r#"<circle fill="none" stroke="currentColor" stroke-width="2" cx="12" cy="12" r="10"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 12h20M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z"/>"#,
};

pub(crate) static FLEET_VIRTUAL_MACHINE: Icon = Icon {
    name: "lucide-monitor",
    view: 24.0,
    body: r#"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" x="2" y="3" width="20" height="15" rx="2"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M8 21h8m-4-3v3"/>"#,
};

pub(crate) static FLEET_APPLE: Icon = Icon {
    name: "bootstrap-apple",
    view: 16.0,
    body: include_str!("../assets/fleet-logos/apple.svg"),
};

pub(crate) static FLEET_LINUX: Icon = Icon {
    name: "bootstrap-tux",
    view: 16.0,
    body: include_str!("../assets/fleet-logos/tux.svg"),
};

pub(crate) static FLEET_WINDOWS: Icon = Icon {
    name: "bootstrap-windows",
    view: 16.0,
    body: include_str!("../assets/fleet-logos/windows.svg"),
};

pub(crate) static FLEET_QR: Icon = Icon {
    name: "beale-fleet-qr",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6"/><rect x="6" y="6" width="5" height="5" fill="currentColor"/><rect x="13" y="6" width="5" height="5" fill="currentColor"/><rect x="6" y="13" width="5" height="5" fill="currentColor"/><path fill="none" stroke="currentColor" stroke-width="2" d="M14 14h2v2h-2zm4 0h2v2h-2zm-4 4h2v2h-2zm4 0h2v2h-2z"/>"#,
};

pub(crate) static PLUGINS: Icon = Icon {
    name: "lucide-plug",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 22v-5"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9 8V2"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 8V2"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/>"#,
};

// OpenCode Browse mark, MIT. See assets/plugin-logos/LICENSE and SOURCES.md.
pub(crate) static OPENCODE_BROWSE: Icon = Icon {
    name: "opencode-browse",
    view: 320.0,
    body: include_str!("../assets/plugin-logos/opencode-browse.svg"),
};

pub(crate) static FEATURES: Icon = Icon {
    name: "beale-features",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 3 2.8 8 12 13l9.2-5L12 3ZM2.8 12 12 17l9.2-5M2.8 16 12 21l9.2-5"/>"#,
};

pub(crate) static RESEARCH_KITS: Icon = Icon {
    name: "beale-research-kits",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 6c-2.2-1.6-5-2-9-1.5v14c4-.5 6.8 0 9 1.5 2.2-1.5 5-2 9-1.5v-14c-4-.5-6.8-.1-9 1.5ZM12 6v14"/>"#,
};

pub(crate) static SETTINGS: Icon = Icon {
    name: "lucide-settings",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915"/><circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="12" cy="12" r="3"/>"#,
};

pub(crate) static SAFETY: Icon = Icon {
    name: "beale-shield-check",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 22c-5-2.7-8-6-8-11V5l8-3 8 3v6c0 5-3 8.3-8 11Z"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m9 12 2 2 4-4"/>"#,
};

pub(crate) static SIDEBAR: Icon = Icon {
    name: "lucide-panel-left",
    view: 24.0,
    body: r#"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="18" height="18" x="3" y="3" rx="2"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9 3v18"/>"#,
};

pub(crate) static VIEW: Icon = Icon {
    name: "beale-open-in-canvas",
    view: 24.0,
    body: r#"<rect x="3" y="3" width="18" height="18" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="m9 15 6-6M9 9h6v6" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(crate) static SESSION_SIDENAV: Icon = Icon {
    name: "lucide-list",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M8 6h13M8 12h13M8 18h13"/><circle cx="4" cy="6" r="1" fill="currentColor"/><circle cx="4" cy="12" r="1" fill="currentColor"/><circle cx="4" cy="18" r="1" fill="currentColor"/>"#,
};

pub(crate) static SESSION_PANEL: Icon = Icon {
    name: "lucide-panel-right",
    view: 24.0,
    body: r#"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="18" height="18" x="3" y="3" rx="2"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 3v18"/>"#,
};

pub(crate) static SESSION_TOKENS: Icon = Icon {
    name: "beale-session-tokens",
    view: 16.0,
    body: r#"<circle cx="6" cy="6" r="4" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M12 7a4 4 0 1 1-5 5" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/><path d="M6 4v4m5 2v4" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
};

pub(crate) static CLOCK: Icon = Icon {
    name: "beale-clock",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="2"/><path d="M12 7v5l3 2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(crate) static TYPOGRAPHY: Icon = Icon {
    name: "beale-typography",
    view: 24.0,
    body: r#"<path d="M4 7V4h16v3M12 4v16M8 20h8" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(crate) static STOP: Icon = Icon {
    name: "beale-stop",
    view: 24.0,
    body: r#"<rect x="5" y="5" width="14" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="2"/>"#,
};

pub(crate) static SESSION_CACHE_RATE: Icon = Icon {
    name: "beale-session-cache-rate",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="m5 11 6-6" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/><circle cx="5" cy="5" r="0.75" fill="currentColor"/><circle cx="11" cy="11" r="0.75" fill="currentColor"/>"#,
};

pub(crate) static SESSION_TRACKING: Icon = Icon {
    name: "beale-session-tracking",
    view: 16.0,
    body: r#"<path d="M2 2v12h12M5 11l3-3 2 2 3-5" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(crate) static SESSION_FINDINGS: Icon = Icon {
    name: "beale-session-findings",
    view: 16.0,
    body: r#"<rect x="3" y="2" width="10" height="12" rx="1" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M6 6h4M6 9h4" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
};

pub(crate) static ARROW_LEFT: Icon = Icon {
    name: "lucide-arrow-left",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m12 19-7-7 7-7"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M19 12H5"/>"#,
};

pub(crate) static ARROW_RIGHT: Icon = Icon {
    name: "lucide-arrow-right",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M5 12h14"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m12 5 7 7-7 7"/>"#,
};

pub(crate) static ARROW_UP: Icon = Icon {
    name: "lucide-arrow-up",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m5 12 7-7 7 7M12 19V5"/>"#,
};

pub(crate) static ARROW_DOWN: Icon = Icon {
    name: "lucide-arrow-down",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m5 12 7 7 7-7M12 5v14"/>"#,
};

pub(crate) static MINIMIZE: Icon = Icon {
    name: "lucide-minus",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M5 12h14"/>"#,
};

pub(crate) static MAXIMIZE: Icon = Icon {
    name: "lucide-square",
    view: 24.0,
    body: r#"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="18" height="18" x="3" y="3" rx="2"/>"#,
};

pub(crate) static CLOSE: Icon = Icon {
    name: "lucide-x",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M18 6 6 18"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m6 6 12 12"/>"#,
};

pub(crate) static CHEVRON_DOWN: Icon = Icon {
    name: "lucide-chevron-down",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m6 9 6 6 6-6"/>"#,
};

pub(crate) static CHEVRON_UP: Icon = Icon {
    name: "lucide-chevron-up",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m18 15-6-6-6 6"/>"#,
};

pub(crate) static CHEVRON_RIGHT: Icon = Icon {
    name: "lucide-chevron-right",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m9 18 6-6-6-6"/>"#,
};

pub(crate) static BRAIN: Icon = Icon {
    name: "beale-brain",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M11.5 5.5C10.3 3.1 7.2 2.7 5.8 4.7 3.5 4.8 2.5 7.2 3.8 9 1.9 10.2 1.8 13.2 3.9 14.3 3.2 16.6 4.7 18.4 6.8 18.5 7.5 20.9 10.4 21.5 11.5 19.2Z"/><path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M12.5 5.5C13.7 3.1 16.8 2.7 18.2 4.7 20.5 4.8 21.5 7.2 20.2 9 22.1 10.2 22.2 13.2 20.1 14.3 20.8 16.6 19.3 18.4 17.2 18.5 16.5 20.9 13.6 21.5 12.5 19.2Z"/><path fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" d="M7.2 6.2c-1.4 1.3-1 3.3.5 4.1M4.1 12.1c2.4-.6 4.2.5 4.4 2.7M7.3 18.4c-.5-2.1.8-3.7 2.6-4M16.8 6.2c1.4 1.3 1 3.3-.5 4.1m3.7 1.8c-2.4-.6-4.2.5-4.4 2.7m1.2 3.6c.5-2.1-.8-3.7-2.6-4"/>"#,
};

pub(crate) static AGENT: Icon = Icon {
    name: "lucide-bot",
    view: 24.0,
    body: r#"<rect x="3" y="8" width="18" height="13" rx="3" fill="none" stroke="currentColor" stroke-width="2"/><path d="M12 8V4m-2 0h4M3 14H1m22 0h-2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><circle cx="8.5" cy="14" r="1" fill="currentColor"/><circle cx="15.5" cy="14" r="1" fill="currentColor"/>"#,
};

pub(crate) static CAPACITY: Icon = Icon {
    name: "beale-capacity",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M5.3 18a9 9 0 1 1 13.4 0ZM12 5v2M5.6 8l1.5 1.5M18.4 8l-1.5 1.5M12 13l3-3"/><circle fill="currentColor" cx="12" cy="13" r="1.5"/>"#,
};

pub(crate) static SWARM: Icon = Icon {
    name: "beale-swarm",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M8 5h8M5 8v8M19 8v8M8 19h8M7.2 7.2l9.6 9.6"/><g fill="none" stroke="currentColor" stroke-width="2"><circle cx="5" cy="5" r="3"/><circle cx="19" cy="5" r="3"/><circle cx="5" cy="19" r="3"/><circle cx="19" cy="19" r="3"/></g>"#,
};

pub(crate) static WRENCH: Icon = Icon {
    name: "lucide-wrench",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94z"/>"#,
};

pub(crate) static TERMINAL: Icon = Icon {
    name: "lucide-terminal",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m4 17 6-6-6-6M12 19h8"/>"#,
};

pub(crate) static CHECK: Icon = Icon {
    name: "lucide-check",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M20 6 9 17l-5-5"/>"#,
};

pub(crate) static REVERT: Icon = Icon {
    name: "lucide-rotate-ccw",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 3v5h5"/>"#,
};

pub(crate) static APPEARANCE: Icon = Icon {
    name: "lucide-palette",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z"/><circle fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="13.5" cy="6.5" r=".5"/><circle fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="17.5" cy="10.5" r=".5"/><circle fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="6.5" cy="12.5" r=".5"/><circle fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="8.5" cy="7.5" r=".5"/>"#,
};

pub(crate) static PROVIDERS: Icon = Icon {
    name: "lucide-server-cog",
    view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m10.852 14.772-.383.923"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M13.148 14.772a3 3 0 1 0-2.296-5.544l-.383-.923"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m13.148 9.228.383-.923"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m13.53 15.696-.382-.924a3 3 0 1 1-2.296-5.544"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m14.772 10.852.923-.383"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m14.772 13.148.923.383"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4.5 10H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2h-.5"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4.5 14H4a2 2 0 0 0-2 2v4a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-4a2 2 0 0 0-2-2h-.5"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M6 18h.01"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M6 6h.01"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m9.228 10.852-.923-.383"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m9.228 13.148-.923.383"/>"#,
};

pub(crate) static ARCHIVE: Icon = Icon {
    name: "lucide-archive",
    view: 24.0,
    body: r#"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="20" height="5" x="2" y="3" rx="1"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8"/><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M10 12h4"/>"#,
};

pub(crate) static SETTINGS_FILLED: Icon = Icon {
    name: "beale-settings-filled",
    view: 24.0,
    body: r#"<path d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.321-1.915zM15 12a3 3 0 1 0-6 0 3 3 0 0 0 6 0z" fill="currentColor" fill-rule="evenodd"/>"#,
};

// Devicon Docker vector, MIT. See assets/fleet-logos/DEVICON-LICENSE and SOURCES.md.
pub(crate) static DOCKER: Icon = Icon {
    name: "devicon-docker",
    view: 128.0,
    body: include_str!("../assets/fleet-logos/docker.svg"),
};

// Devicon Podman vector, MIT. See assets/fleet-logos/DEVICON-LICENSE and SOURCES.md.
pub(crate) static PODMAN: Icon = Icon {
    name: "devicon-podman",
    view: 128.0,
    body: include_str!("../assets/fleet-logos/podman.svg"),
};

#[cfg(test)]
mod tests {
    use super::{
        AGENT, AUTOMATION_ACTIVE, AUTOMATIONS_FILLED, CAPACITY, DOCKER, FILTER, FINDINGS,
        FLEET_APPLE, FLEET_LINUX, FLEET_WINDOWS, HEXAGON_FILLED, HIVE, HOME_FILLED,
        OPENCODE_BROWSE, PODMAN, SESSION_CACHE_RATE, SESSION_FINDINGS, SESSION_SIDENAV,
        SESSION_TOKENS, SESSION_TRACKING, SETTINGS_FILLED, SWARM, TRACKING, VIEW,
        WORKSPACE_SURFACES,
    };

    #[test]
    fn vendor_svgs_rasterize_in_rune() {
        for mark in [&FLEET_APPLE, &FLEET_WINDOWS, &FLEET_LINUX, &DOCKER, &PODMAN] {
            let coverage = rune::text::icon_coverage(mark, 32);
            assert!(
                coverage.iter().filter(|&&pixel| pixel > 0).count() > 40,
                "{} did not rasterize",
                mark.name
            );
        }
    }

    #[test]
    fn browse_mark_retains_its_open_center_at_card_size() {
        let coverage = rune::text::icon_coverage(&OPENCODE_BROWSE, 24);
        assert!(coverage[2 * 24 + 12] > 0);
        assert_eq!(coverage[7 * 24 + 12], 0);
        assert!(coverage[15 * 24 + 12] > 0);
        assert_eq!(coverage[12 * 24 + 1], 0);
    }

    #[test]
    fn active_rail_icons_rasterize_in_rune() {
        for mark in [&HOME_FILLED, &AUTOMATIONS_FILLED, &HIVE, &SETTINGS_FILLED] {
            let coverage = rune::text::icon_coverage(mark, 32);
            assert!(
                coverage.iter().filter(|&&pixel| pixel > 0).count() > 40,
                "{} did not rasterize",
                mark.name
            );
        }
    }

    #[test]
    fn automation_action_icons_rasterize_in_rune() {
        let mark = &AUTOMATION_ACTIVE;
        let coverage = rune::text::icon_coverage(mark, 32);
        assert!(
            coverage.iter().filter(|&&pixel| pixel > 0).count() > 40,
            "{} did not rasterize",
            mark.name
        );
    }

    #[test]
    fn workspace_view_icons_rasterize_at_button_size() {
        for mark in [
            &WORKSPACE_SURFACES,
            &FINDINGS,
            &HEXAGON_FILLED,
            &SESSION_SIDENAV,
            &TRACKING,
            &VIEW,
            &FILTER,
        ] {
            let coverage = rune::text::icon_coverage(mark, 17);
            assert!(coverage.iter().filter(|&&pixel| pixel > 0).count() > 20);
        }
    }

    #[test]
    fn session_usage_icons_rasterize_at_row_size() {
        for mark in [
            &SESSION_TOKENS,
            &SESSION_CACHE_RATE,
            &SESSION_TRACKING,
            &AGENT,
            &CAPACITY,
            &SWARM,
            &SESSION_FINDINGS,
        ] {
            let coverage = rune::text::icon_coverage(mark, 16);
            assert!(coverage.iter().filter(|&&pixel| pixel > 0).count() > 20);
        }
    }
}
