use crate::prelude::*;
use crate::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SelectedView {
    Mail,
    Calendar,
}

#[derive(Clone, Debug)]
pub(crate) struct DensityTokens {
    pub(crate) level: u8,
    pub(crate) sidebar_row_height: f32,
    pub(crate) message_row_height: f32,
}

impl DensityTokens {
    pub(crate) fn new(level: u8) -> Self {
        let level = level.min(8);
        let relaxed = level as f32;
        Self {
            level,
            sidebar_row_height: 28.0 + relaxed * 2.0,
            message_row_height: 52.0 + relaxed * 4.0,
        }
    }
}

impl Default for DensityTokens {
    fn default() -> Self {
        Self::new(4)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NativeLayoutPreferences {
    pub(crate) sidebar_width: u16,
    pub(crate) message_list_width: u16,
}

impl Default for NativeLayoutPreferences {
    fn default() -> Self {
        Self {
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            message_list_width: DEFAULT_MESSAGE_LIST_WIDTH,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativePreferences {
    pub(crate) theme: ThemeMode,
    pub(crate) density_level: u8,
    pub(crate) layout: NativeLayoutPreferences,
    pub(crate) remote_image_allowlist: BTreeSet<String>,
    pub(crate) undo_window_secs: u8,
    pub(crate) mark_read_delay_secs: u8,
    pub(crate) reply_all_default: bool,
    pub(crate) conversation_view: bool,
    pub(crate) notifications_enabled: bool,
    pub(crate) notify_inbox_only: bool,
    /// Opt-in local crash reports (default off).
    pub(crate) crash_reporting_enabled: bool,
    /// Accounts whose new mail raises no notification and adds nothing to the
    /// unread badge.
    pub(crate) notify_muted_accounts: BTreeSet<String>,
    /// Shortcut action id -> keystroke overrides (`key.<id>=<keystroke>`).
    pub(crate) key_overrides: BTreeMap<String, String>,
}

impl NativePreferences {
    pub(crate) fn from_state(state: &NativeAppState) -> Self {
        Self {
            theme: state.theme.clone(),
            density_level: state.density.level,
            layout: state.layout,
            remote_image_allowlist: state.remote_image_allowlist.clone(),
            undo_window_secs: state.undo_window_secs,
            mark_read_delay_secs: state.mark_read_delay_secs,
            reply_all_default: state.reply_all_default,
            conversation_view: state.conversation_view,
            notifications_enabled: state.notifications_enabled,
            notify_inbox_only: state.notify_inbox_only,
            crash_reporting_enabled: state.crash_reporting_enabled,
            notify_muted_accounts: state.notify_muted_accounts.clone(),
            key_overrides: state.key_overrides.clone(),
        }
    }

    pub(crate) fn apply_to_state(&self, state: &mut NativeAppState) {
        state.theme = self.theme.clone();
        state.density = DensityTokens::new(self.density_level);
        state.layout = self.layout;
        state.remote_image_allowlist = self.remote_image_allowlist.clone();
        state.undo_window_secs = self.undo_window_secs;
        state.mark_read_delay_secs = self.mark_read_delay_secs;
        state.reply_all_default = self.reply_all_default;
        state.conversation_view = self.conversation_view;
        state.notifications_enabled = self.notifications_enabled;
        state.notify_inbox_only = self.notify_inbox_only;
        state.crash_reporting_enabled = self.crash_reporting_enabled;
        set_crash_reporting_enabled(self.crash_reporting_enabled);
        state.notify_muted_accounts = self.notify_muted_accounts.clone();
        set_defer_mark_read(self.mark_read_delay_secs > 0);
        state.key_overrides = self.key_overrides.clone();
    }
}

impl Default for NativePreferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            density_level: DensityTokens::default().level,
            layout: NativeLayoutPreferences::default(),
            remote_image_allowlist: BTreeSet::new(),
            undo_window_secs: DEFAULT_UNDO_WINDOW_SECS,
            mark_read_delay_secs: DEFAULT_MARK_READ_DELAY_SECS,
            reply_all_default: DEFAULT_REPLY_ALL_DEFAULT,
            conversation_view: DEFAULT_CONVERSATION_VIEW,
            notifications_enabled: DEFAULT_NOTIFICATIONS_ENABLED,
            notify_inbox_only: DEFAULT_NOTIFY_INBOX_ONLY,
            crash_reporting_enabled: false,
            notify_muted_accounts: BTreeSet::new(),
            key_overrides: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub(crate) struct ComposeState {
    pub(crate) discard_pending: bool,
    pub(crate) open: bool,
    pub(crate) mode: Option<String>,
    pub(crate) account_id: Option<String>,
    pub(crate) draft_id: Option<String>,
    pub(crate) to: Vec<String>,
    pub(crate) cc: Vec<String>,
    pub(crate) bcc: Vec<String>,
    pub(crate) subject: Option<String>,
    pub(crate) body: String,
    pub(crate) attachments: Vec<OutgoingAttachment>,
    pub(crate) autosaving: bool,
    pub(crate) autosave_dirty: bool,
    pub(crate) session_generation: u64,
    pub(crate) in_reply_to: Option<String>,
    pub(crate) quoted_text: Option<String>,
    pub(crate) quoted_from: Option<String>,
    pub(crate) signature: Option<String>,
    pub(crate) signature_loading: bool,
    pub(crate) identities: Vec<Identity>,
    /// Chosen From identity; `None` sends From the account's default.
    pub(crate) identity_id: Option<String>,
    /// Sign the message with the sender's stored key.
    pub(crate) crypto_sign: bool,
    /// Encrypt the message to the recipients' stored keys.
    pub(crate) crypto_encrypt: bool,
    /// Scheme for signing/encryption; `None` means OpenPGP.
    pub(crate) crypto_protocol: Option<SignatureProtocol>,
    pub(crate) show_cc: bool,
    pub(crate) show_bcc: bool,
    pub(crate) recipient_suggestions_query: Option<String>,
    pub(crate) recipient_suggestions: Vec<Contact>,
    pub(crate) recipient_suggestions_resource: AsyncResource<Vec<Contact>, String>,
    pub(crate) revision: u64,
    pub(crate) sending: bool,
    pub(crate) error: Option<String>,
    pub(crate) notice: Option<String>,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub(crate) struct ModalStates {
    pub(crate) account_setup_open: bool,
    pub(crate) settings_open: bool,
    pub(crate) advanced_search_open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NativeSearchSuggestion {
    Message(MessageSuggestion),
    Event(CalendarSuggestion),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchState {
    pub(crate) query: String,
    pub(crate) submitted_query: Option<String>,
    pub(crate) pending_query: Option<DebouncedSearch>,
    pub(crate) condition_group: Option<ConditionGroup>,
    pub(crate) previous_source: Option<NativeMessageSource>,
    pub(crate) suggestions_query: Option<String>,
    pub(crate) suggestions: Vec<NativeSearchSuggestion>,
    pub(crate) suggestions_open: bool,
    pub(crate) suggestions_resource: AsyncResource<Vec<NativeSearchSuggestion>, String>,
    pub(crate) suggestion_list: SuggestionListState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DebouncedSearch {
    pub(crate) query: String,
    pub(crate) due_at: Instant,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub(crate) struct PaletteState {
    pub(crate) open: bool,
    pub(crate) query: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NativeSyncStatus {
    pub(crate) connected: bool,
    pub(crate) syncing: bool,
    pub(crate) account_id: Option<String>,
    pub(crate) folder: Option<String>,
    pub(crate) done: i64,
    pub(crate) total: i64,
    pub(crate) last_message: Option<String>,
    pub(crate) last_error: Option<String>,
    pub(crate) completed_at: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NativeSyncUpdate {
    Connecting,
    Connected,
    Event(SyncEvent),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingUndo {
    pub(crate) mutation: NativeMessageMutation,
    pub(crate) expires_at: Instant,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct NativeAppState {
    pub(crate) show_shortcut_help: bool,
    pub(crate) api_base_url: String,
    pub(crate) auth_required: bool,
    /// No application user exists yet: open the sign-in form in setup mode.
    pub(crate) first_run_setup: bool,
    pub(crate) theme: ThemeMode,
    pub(crate) density: DensityTokens,
    pub(crate) layout: NativeLayoutPreferences,
    pub(crate) selected_view: SelectedView,
    pub(crate) selected_folder: Option<String>,
    pub(crate) selected_label: Option<String>,
    pub(crate) selected_message: Option<String>,
    pub(crate) selected_message_ids: Vec<String>,
    pub(crate) expanded_thread_keys: BTreeSet<String>,
    pub(crate) expanded_stack_message_ids: BTreeSet<String>,
    pub(crate) selected_full_message: Option<FullMessage>,
    pub(crate) quoted_text_expanded: bool,
    pub(crate) pending_undo: Option<PendingUndo>,
    pub(crate) move_notice: Option<MoveNotice>,
    pub(crate) pending_send: Option<PendingSend>,
    pub(crate) selected_message_resource: AsyncResource<FullMessage, String>,
    pub(crate) selected_message_labels: Vec<Label>,
    pub(crate) selected_message_labels_resource: AsyncResource<Vec<Label>, String>,
    pub(crate) selected_invitation: Option<InviteCardState>,
    pub(crate) attachment_busy: bool,
    pub(crate) attachment_transfer: Option<AttachmentTransfer>,
    pub(crate) attachment_notice: Option<String>,
    pub(crate) attachment_error: Option<String>,
    pub(crate) pending_unsafe_attachment: Option<String>,
    pub(crate) attachment_preview: Option<AttachmentPreview>,
    pub(crate) show_external_images: bool,
    pub(crate) remote_image_allowlist: BTreeSet<String>,
    pub(crate) undo_window_secs: u8,
    pub(crate) mark_read_delay_secs: u8,
    pub(crate) reply_all_default: bool,
    pub(crate) conversation_view: bool,
    pub(crate) notifications_enabled: bool,
    pub(crate) notify_inbox_only: bool,
    pub(crate) crash_reporting_enabled: bool,
    pub(crate) notify_muted_accounts: BTreeSet<String>,
    /// Selected unread message waiting for the mark-as-read delay to elapse.
    pub(crate) pending_mark_read: Option<PendingMarkRead>,
    /// Notifications raised by the latest refresh, drained by the app tick.
    pub(crate) outgoing_notifications: Vec<DesktopNotification>,
    pub(crate) key_overrides: BTreeMap<String, String>,
    pub(crate) pending_external_link: Option<String>,
    pub(crate) selected_event: Option<String>,
    pub(crate) calendar_week_start: NaiveDate,
    pub(crate) calendar_events: Vec<CalendarEvent>,
    pub(crate) calendar_events_resource: AsyncResource<Vec<CalendarEvent>, String>,
    pub(crate) calendar_event_links_event: Option<String>,
    pub(crate) calendar_event_links: Vec<EventLink>,
    pub(crate) calendar_event_links_resource: AsyncResource<Vec<EventLink>, String>,
    pub(crate) search: SearchState,
    pub(crate) search_event_results: Vec<CalendarSearchResult>,
    pub(crate) messages: Vec<Message>,
    pub(crate) messages_resource: AsyncResource<Vec<Message>, String>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) accounts_resource: AsyncResource<Vec<Account>, String>,
    pub(crate) labels: Vec<Label>,
    pub(crate) folders_by_account: BTreeMap<String, Vec<Folder>>,
    pub(crate) compose: ComposeState,
    pub(crate) modals: ModalStates,
    pub(crate) palette: PaletteState,
    pub(crate) sync: NativeSyncStatus,
    pub(crate) last_error: Option<String>,
}

impl Default for NativeAppState {
    fn default() -> Self {
        Self {
            show_shortcut_help: false,
            api_base_url: String::new(),
            auth_required: true,
            first_run_setup: false,
            theme: ThemeMode::Dark,
            density: DensityTokens::default(),
            layout: NativeLayoutPreferences::default(),
            selected_view: SelectedView::Mail,
            selected_folder: None,
            selected_label: None,
            selected_message: None,
            selected_message_ids: Vec::new(),
            expanded_thread_keys: BTreeSet::new(),
            expanded_stack_message_ids: BTreeSet::new(),
            selected_full_message: None,
            quoted_text_expanded: false,
            pending_undo: None,
            move_notice: None,
            pending_send: None,
            selected_message_resource: AsyncResource::new(),
            selected_message_labels: Vec::new(),
            selected_message_labels_resource: AsyncResource::new(),
            selected_invitation: None,
            attachment_busy: false,
            attachment_transfer: None,
            attachment_notice: None,
            attachment_error: None,
            pending_unsafe_attachment: None,
            attachment_preview: None,
            show_external_images: false,
            remote_image_allowlist: BTreeSet::new(),
            undo_window_secs: DEFAULT_UNDO_WINDOW_SECS,
            mark_read_delay_secs: DEFAULT_MARK_READ_DELAY_SECS,
            reply_all_default: DEFAULT_REPLY_ALL_DEFAULT,
            conversation_view: DEFAULT_CONVERSATION_VIEW,
            notifications_enabled: DEFAULT_NOTIFICATIONS_ENABLED,
            notify_inbox_only: DEFAULT_NOTIFY_INBOX_ONLY,
            crash_reporting_enabled: false,
            notify_muted_accounts: BTreeSet::new(),
            pending_mark_read: None,
            outgoing_notifications: Vec::new(),
            key_overrides: BTreeMap::new(),
            pending_external_link: None,
            selected_event: None,
            calendar_week_start: current_calendar_week_start(),
            calendar_events: Vec::new(),
            calendar_events_resource: AsyncResource::new(),
            calendar_event_links_event: None,
            calendar_event_links: Vec::new(),
            calendar_event_links_resource: AsyncResource::new(),
            search: SearchState::default(),
            search_event_results: Vec::new(),
            messages: Vec::new(),
            messages_resource: AsyncResource::new(),
            accounts: Vec::new(),
            accounts_resource: AsyncResource::new(),
            labels: Vec::new(),
            folders_by_account: BTreeMap::new(),
            compose: ComposeState::default(),
            modals: ModalStates::default(),
            palette: PaletteState::default(),
            sync: NativeSyncStatus::default(),
            last_error: None,
        }
    }
}
