//! Desktop UI string catalogue and locale-aware date formatting (email-rs #92).
//!
//! The catalogue follows the shared `email-ui` pattern from #72: message ids
//! are kept apart from their English text, `count` selects the plural form,
//! and every lookup falls back to en-US. Dates and times follow the configured
//! locale (`EMAIL_RS_LOCALE`, then `LC_ALL`, `LC_TIME`, `LANG`), which decides
//! the date order and whether times use a 12- or 24-hour clock.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use chrono::{DateTime, Datelike as _, Local, TimeZone};

// ---------------------------------------------------------------------------
// String catalogue
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Msg {
    // Sign-in
    SignInTitle,
    FirstRunTitle,
    FirstRunSetup,
    HaveUser,
    SignIn,
    CreateUser,
    Working,
    UsernameLabel,
    PasswordLabel,
    CredentialsRequired,
    ShowPassword,
    HidePassword,
    PasswordHint,
    // Sidebar
    SearchMail,
    Mail,
    Calendar,
    Compose,
    SmartFolders,
    Accounts,
    AddAccount,
    Labels,
    NoAccounts,
    NoLabels,
    LoadingAccounts,
    Settings,
    // Reading pane / message list
    NoDate,
    NoSubject,
    UnknownSender,
    RightToLeft,
    // Settings
    Close,
    // Status bar
    UnreadMessages,
    Syncing,
    SyncingProgress,
    SyncComplete,
    // Calendar
    AllDay,
}

impl Msg {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 35] = [
        Self::SignInTitle,
        Self::FirstRunTitle,
        Self::FirstRunSetup,
        Self::HaveUser,
        Self::SignIn,
        Self::CreateUser,
        Self::Working,
        Self::UsernameLabel,
        Self::PasswordLabel,
        Self::CredentialsRequired,
        Self::ShowPassword,
        Self::HidePassword,
        Self::PasswordHint,
        Self::SearchMail,
        Self::Mail,
        Self::Calendar,
        Self::Compose,
        Self::SmartFolders,
        Self::Accounts,
        Self::AddAccount,
        Self::Labels,
        Self::NoAccounts,
        Self::NoLabels,
        Self::LoadingAccounts,
        Self::Settings,
        Self::NoDate,
        Self::NoSubject,
        Self::UnknownSender,
        Self::RightToLeft,
        Self::Close,
        Self::UnreadMessages,
        Self::Syncing,
        Self::SyncingProgress,
        Self::SyncComplete,
        Self::AllDay,
    ];
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Args(BTreeMap<&'static str, String>);

impl Args {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn arg(mut self, name: &'static str, value: impl ToString) -> Self {
        self.0.insert(name, value.to_string());
        self
    }

    /// Sets `count`, which also selects the plural variant.
    pub(crate) fn count(self, count: i64) -> Self {
        self.arg("count", count)
    }
}

#[derive(Clone, Copy)]
struct Entry {
    other: &'static str,
    one: Option<&'static str>,
    zero: Option<&'static str>,
}

const fn plain(other: &'static str) -> Entry {
    Entry {
        other,
        one: None,
        zero: None,
    }
}

fn english(id: Msg) -> Entry {
    match id {
        Msg::SignInTitle => plain("Sign in to email-rs"),
        Msg::FirstRunTitle => plain("Set up email-rs"),
        Msg::FirstRunSetup => plain("First-run setup"),
        Msg::HaveUser => plain("I already have a user"),
        Msg::SignIn => plain("Sign in"),
        Msg::CreateUser => plain("Create user"),
        Msg::Working => plain("Working..."),
        Msg::UsernameLabel => plain("Username"),
        Msg::PasswordLabel => plain("Password"),
        Msg::CredentialsRequired => plain("Username and password are required"),
        Msg::ShowPassword => plain("Show"),
        Msg::HidePassword => plain("Hide"),
        Msg::PasswordHint => plain("Use at least 12 characters"),
        Msg::SearchMail => plain("Search mail"),
        Msg::Mail => plain("Mail"),
        Msg::Calendar => plain("Calendar"),
        Msg::Compose => plain("Compose"),
        Msg::SmartFolders => plain("Smart folders"),
        Msg::Accounts => plain("Accounts"),
        Msg::AddAccount => plain("Add account"),
        Msg::Labels => plain("Labels"),
        Msg::NoAccounts => plain("No accounts configured"),
        Msg::NoLabels => plain("No labels loaded"),
        Msg::LoadingAccounts => plain("Loading accounts..."),
        Msg::Settings => plain("Settings"),
        Msg::NoDate => plain("No date"),
        Msg::NoSubject => plain("(no subject)"),
        Msg::UnknownSender => plain("Unknown sender"),
        Msg::RightToLeft => plain("Right-to-left ({lang})"),
        Msg::Close => plain("Close"),
        Msg::UnreadMessages => Entry {
            other: "{count} unread messages",
            one: Some("{count} unread message"),
            zero: Some("No unread messages"),
        },
        Msg::Syncing => plain("Syncing"),
        Msg::SyncingProgress => plain("Syncing {done} of {total}"),
        Msg::SyncComplete => plain("Sync complete"),
        Msg::AllDay => plain("All day"),
    }
}

fn de(id: Msg) -> Entry {
    match id {
        Msg::SignInTitle => plain("Bei email-rs anmelden"),
        Msg::FirstRunTitle => plain("email-rs einrichten"),
        Msg::FirstRunSetup => plain("Ersteinrichtung"),
        Msg::HaveUser => plain("Ich habe bereits ein Konto"),
        Msg::SignIn => plain("Anmelden"),
        Msg::CreateUser => plain("Benutzer anlegen"),
        Msg::Working => plain("Wird bearbeitet..."),
        Msg::UsernameLabel => plain("Benutzername"),
        Msg::PasswordLabel => plain("Passwort"),
        Msg::CredentialsRequired => plain("Benutzername und Passwort sind erforderlich"),
        Msg::ShowPassword => plain("Anzeigen"),
        Msg::HidePassword => plain("Verbergen"),
        Msg::PasswordHint => plain("Mindestens 12 Zeichen verwenden"),
        Msg::SearchMail => plain("E-Mails durchsuchen"),
        Msg::Mail => plain("E-Mail"),
        Msg::Calendar => plain("Kalender"),
        Msg::Compose => plain("Verfassen"),
        Msg::SmartFolders => plain("Intelligente Ordner"),
        Msg::Accounts => plain("Konten"),
        Msg::AddAccount => plain("Konto hinzufügen"),
        Msg::Labels => plain("Labels"),
        Msg::NoAccounts => plain("Keine Konten eingerichtet"),
        Msg::NoLabels => plain("Keine Labels geladen"),
        Msg::LoadingAccounts => plain("Konten werden geladen..."),
        Msg::Settings => plain("Einstellungen"),
        Msg::NoDate => plain("Kein Datum"),
        Msg::NoSubject => plain("(kein Betreff)"),
        Msg::UnknownSender => plain("Unbekannter Absender"),
        Msg::RightToLeft => plain("Rechts-nach-links ({lang})"),
        Msg::Close => plain("Schließen"),
        Msg::UnreadMessages => Entry {
            other: "{count} ungelesene Nachrichten",
            one: Some("{count} ungelesene Nachricht"),
            zero: Some("Keine ungelesenen Nachrichten"),
        },
        Msg::Syncing => plain("Synchronisierung"),
        Msg::SyncingProgress => plain("Synchronisierung {done} von {total}"),
        Msg::SyncComplete => plain("Synchronisierung abgeschlossen"),
        Msg::AllDay => plain("Ganztägig"),
    }
}

fn fr(id: Msg) -> Entry {
    match id {
        Msg::SignInTitle => plain("Se connecter à email-rs"),
        Msg::FirstRunTitle => plain("Configurer email-rs"),
        Msg::FirstRunSetup => plain("Première configuration"),
        Msg::HaveUser => plain("J'ai déjà un utilisateur"),
        Msg::SignIn => plain("Se connecter"),
        Msg::CreateUser => plain("Créer un utilisateur"),
        Msg::Working => plain("En cours..."),
        Msg::UsernameLabel => plain("Nom d'utilisateur"),
        Msg::PasswordLabel => plain("Mot de passe"),
        Msg::CredentialsRequired => plain("Le nom d'utilisateur et le mot de passe sont requis"),
        Msg::ShowPassword => plain("Afficher"),
        Msg::HidePassword => plain("Masquer"),
        Msg::PasswordHint => plain("Utilisez au moins 12 caractères"),
        Msg::SearchMail => plain("Rechercher dans le courrier"),
        Msg::Mail => plain("Courrier"),
        Msg::Calendar => plain("Calendrier"),
        Msg::Compose => plain("Écrire"),
        Msg::SmartFolders => plain("Dossiers intelligents"),
        Msg::Accounts => plain("Comptes"),
        Msg::AddAccount => plain("Ajouter un compte"),
        Msg::Labels => plain("Libellés"),
        Msg::NoAccounts => plain("Aucun compte configuré"),
        Msg::NoLabels => plain("Aucun libellé chargé"),
        Msg::LoadingAccounts => plain("Chargement des comptes..."),
        Msg::Settings => plain("Paramètres"),
        Msg::NoDate => plain("Aucune date"),
        Msg::NoSubject => plain("(sans objet)"),
        Msg::UnknownSender => plain("Expéditeur inconnu"),
        Msg::RightToLeft => plain("De droite à gauche ({lang})"),
        Msg::Close => plain("Fermer"),
        Msg::UnreadMessages => Entry {
            other: "{count} messages non lus",
            one: Some("{count} message non lu"),
            zero: Some("Aucun message non lu"),
        },
        Msg::Syncing => plain("Synchronisation"),
        Msg::SyncingProgress => plain("Synchronisation {done} sur {total}"),
        Msg::SyncComplete => plain("Synchronisation terminée"),
        Msg::AllDay => plain("Toute la journée"),
    }
}

fn es(id: Msg) -> Entry {
    match id {
        Msg::SignInTitle => plain("Iniciar sesión en email-rs"),
        Msg::FirstRunTitle => plain("Configurar email-rs"),
        Msg::FirstRunSetup => plain("Configuración inicial"),
        Msg::HaveUser => plain("Ya tengo un usuario"),
        Msg::SignIn => plain("Iniciar sesión"),
        Msg::CreateUser => plain("Crear usuario"),
        Msg::Working => plain("Procesando..."),
        Msg::UsernameLabel => plain("Nombre de usuario"),
        Msg::PasswordLabel => plain("Contraseña"),
        Msg::CredentialsRequired => plain("Se requieren nombre de usuario y contraseña"),
        Msg::ShowPassword => plain("Mostrar"),
        Msg::HidePassword => plain("Ocultar"),
        Msg::PasswordHint => plain("Usa al menos 12 caracteres"),
        Msg::SearchMail => plain("Buscar correo"),
        Msg::Mail => plain("Correo"),
        Msg::Calendar => plain("Calendario"),
        Msg::Compose => plain("Redactar"),
        Msg::SmartFolders => plain("Carpetas inteligentes"),
        Msg::Accounts => plain("Cuentas"),
        Msg::AddAccount => plain("Añadir cuenta"),
        Msg::Labels => plain("Etiquetas"),
        Msg::NoAccounts => plain("No hay cuentas configuradas"),
        Msg::NoLabels => plain("No hay etiquetas cargadas"),
        Msg::LoadingAccounts => plain("Cargando cuentas..."),
        Msg::Settings => plain("Configuración"),
        Msg::NoDate => plain("Sin fecha"),
        Msg::NoSubject => plain("(sin asunto)"),
        Msg::UnknownSender => plain("Remitente desconocido"),
        Msg::RightToLeft => plain("De derecha a izquierda ({lang})"),
        Msg::Close => plain("Cerrar"),
        Msg::UnreadMessages => Entry {
            other: "{count} mensajes sin leer",
            one: Some("{count} mensaje sin leer"),
            zero: Some("No hay mensajes sin leer"),
        },
        Msg::Syncing => plain("Sincronizando"),
        Msg::SyncingProgress => plain("Sincronizando {done} de {total}"),
        Msg::SyncComplete => plain("Sincronización completada"),
        Msg::AllDay => plain("Todo el día"),
    }
}

fn ar(id: Msg) -> Entry {
    match id {
        Msg::SignInTitle => plain("تسجيل الدخول إلى email-rs"),
        Msg::FirstRunTitle => plain("إعداد email-rs"),
        Msg::FirstRunSetup => plain("الإعداد الأول"),
        Msg::HaveUser => plain("لدي مستخدم بالفعل"),
        Msg::SignIn => plain("تسجيل الدخول"),
        Msg::CreateUser => plain("إنشاء مستخدم"),
        Msg::Working => plain("جارٍ العمل..."),
        Msg::UsernameLabel => plain("اسم المستخدم"),
        Msg::PasswordLabel => plain("كلمة المرور"),
        Msg::CredentialsRequired => plain("اسم المستخدم وكلمة المرور مطلوبان"),
        Msg::ShowPassword => plain("إظهار"),
        Msg::HidePassword => plain("إخفاء"),
        Msg::PasswordHint => plain("استخدم 12 حرفًا على الأقل"),
        Msg::SearchMail => plain("البحث في البريد"),
        Msg::Mail => plain("البريد"),
        Msg::Calendar => plain("التقويم"),
        Msg::Compose => plain("إنشاء رسالة"),
        Msg::SmartFolders => plain("المجلدات الذكية"),
        Msg::Accounts => plain("الحسابات"),
        Msg::AddAccount => plain("إضافة حساب"),
        Msg::Labels => plain("التصنيفات"),
        Msg::NoAccounts => plain("لا توجد حسابات مهيأة"),
        Msg::NoLabels => plain("لم يتم تحميل تصنيفات"),
        Msg::LoadingAccounts => plain("جارٍ تحميل الحسابات..."),
        Msg::Settings => plain("الإعدادات"),
        Msg::NoDate => plain("بلا تاريخ"),
        Msg::NoSubject => plain("(بلا موضوع)"),
        Msg::UnknownSender => plain("مرسل غير معروف"),
        Msg::RightToLeft => plain("من اليمين إلى اليسار ({lang})"),
        Msg::Close => plain("إغلاق"),
        Msg::UnreadMessages => Entry {
            other: "{count} رسائل غير مقروءة",
            one: Some("{count} رسالة غير مقروءة"),
            zero: Some("لا توجد رسائل غير مقروءة"),
        },
        Msg::Syncing => plain("جارٍ المزامنة"),
        Msg::SyncingProgress => plain("جارٍ المزامنة {done} من {total}"),
        Msg::SyncComplete => plain("اكتملت المزامنة"),
        Msg::AllDay => plain("طوال اليوم"),
    }
}

fn he(id: Msg) -> Entry {
    match id {
        Msg::SignInTitle => plain("התחברות ל-email-rs"),
        Msg::FirstRunTitle => plain("הגדרת email-rs"),
        Msg::FirstRunSetup => plain("הגדרה ראשונית"),
        Msg::HaveUser => plain("כבר יש לי משתמש"),
        Msg::SignIn => plain("התחברות"),
        Msg::CreateUser => plain("יצירת משתמש"),
        Msg::Working => plain("בעבודה..."),
        Msg::UsernameLabel => plain("שם משתמש"),
        Msg::PasswordLabel => plain("סיסמה"),
        Msg::CredentialsRequired => plain("נדרשים שם משתמש וסיסמה"),
        Msg::ShowPassword => plain("הצגה"),
        Msg::HidePassword => plain("הסתרה"),
        Msg::PasswordHint => plain("יש להשתמש ב-12 תווים לפחות"),
        Msg::SearchMail => plain("חיפוש בדואר"),
        Msg::Mail => plain("דואר"),
        Msg::Calendar => plain("לוח שנה"),
        Msg::Compose => plain("כתיבה"),
        Msg::SmartFolders => plain("תיקיות חכמות"),
        Msg::Accounts => plain("חשבונות"),
        Msg::AddAccount => plain("הוספת חשבון"),
        Msg::Labels => plain("תוויות"),
        Msg::NoAccounts => plain("לא הוגדרו חשבונות"),
        Msg::NoLabels => plain("לא נטענו תוויות"),
        Msg::LoadingAccounts => plain("טוען חשבונות..."),
        Msg::Settings => plain("הגדרות"),
        Msg::NoDate => plain("ללא תאריך"),
        Msg::NoSubject => plain("(ללא נושא)"),
        Msg::UnknownSender => plain("שולח לא ידוע"),
        Msg::RightToLeft => plain("מימין לשמאל ({lang})"),
        Msg::Close => plain("סגירה"),
        Msg::UnreadMessages => Entry {
            other: "{count} הודעות שלא נקראו",
            one: Some("{count} הודעה שלא נקראה"),
            zero: Some("אין הודעות שלא נקראו"),
        },
        Msg::Syncing => plain("מסנכרן"),
        Msg::SyncingProgress => plain("מסנכרן {done} מתוך {total}"),
        Msg::SyncComplete => plain("הסנכרון הושלם"),
        Msg::AllDay => plain("כל היום"),
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Catalogue {
    locale: String,
}

impl Catalogue {
    pub(crate) fn new(locale: impl Into<String>) -> Self {
        Self {
            locale: locale.into(),
        }
    }

    #[cfg(test)]
    pub(crate) fn locale(&self) -> &str {
        &self.locale
    }

    /// Looks up a message, falling back to en-US, and fills `{name}` args.
    pub(crate) fn get(&self, id: Msg, args: &Args) -> String {
        let entry = self.localized(id).unwrap_or_else(|| english(id));
        let count = args.0.get("count").and_then(|c| c.parse::<i64>().ok());
        let template = match count {
            Some(0) => entry.zero.unwrap_or(entry.other),
            Some(1) => entry.one.unwrap_or(entry.other),
            _ => entry.other,
        };
        args.0
            .iter()
            .fold(template.to_string(), |text, (name, value)| {
                text.replace(&format!("{{{name}}}"), value)
            })
    }

    fn localized(&self, id: Msg) -> Option<Entry> {
        // Every English variant (en-US, en-GB, ...) shares the en-US text;
        // unsupported languages fall back to it as well.
        let lang = language(&self.locale).to_ascii_lowercase();
        match lang.as_str() {
            "en" => Some(english(id)),
            "de" => Some(de(id)),
            "fr" => Some(fr(id)),
            "es" => Some(es(id)),
            "ar" => Some(ar(id)),
            "he" | "iw" => Some(he(id)),
            _ => None,
        }
    }
}

/// Looks up a message in the current locale's catalogue.
pub(crate) fn t(id: Msg) -> String {
    catalogue().get(id, &Args::new())
}

/// Looks up a message with arguments in the current locale's catalogue.
pub(crate) fn t_args(id: Msg, args: Args) -> String {
    catalogue().get(id, &args)
}

fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| Catalogue::new(current_locale().tag.clone()))
}

// ---------------------------------------------------------------------------
// Locale and date formatting
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DateOrder {
    MonthDayYear,
    DayMonthYear,
    YearMonthDay,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Locale {
    pub(crate) tag: String,
    pub(crate) order: DateOrder,
    pub(crate) hour12: bool,
}

impl Default for Locale {
    fn default() -> Self {
        Self::parse("en-US")
    }
}

fn language(tag: &str) -> &str {
    tag.split(['-', '_']).next().unwrap_or(tag)
}

impl Locale {
    /// Parses a BCP 47 tag or POSIX locale name (`en_GB.UTF-8`).
    pub(crate) fn parse(raw: &str) -> Self {
        let base = raw.split(['.', '@']).next().unwrap_or(raw).trim();
        let tag = match base {
            "" | "C" | "POSIX" => "en-US".to_string(),
            other => other.replace('_', "-"),
        };
        let lang = language(&tag).to_ascii_lowercase();
        let region = tag
            .split('-')
            .nth(1)
            .map(str::to_ascii_uppercase)
            .unwrap_or_default();
        let order = match (lang.as_str(), region.as_str()) {
            ("en", "US" | "") | ("en", "PH") => DateOrder::MonthDayYear,
            ("ja" | "zh" | "ko" | "hu" | "lt" | "sv" | "mn", _) => DateOrder::YearMonthDay,
            ("en", "CA") | ("fr", "CA") => DateOrder::YearMonthDay,
            _ => DateOrder::DayMonthYear,
        };
        let hour12 = matches!(
            (lang.as_str(), region.as_str()),
            ("en", "US" | "" | "AU" | "CA" | "NZ" | "PH" | "IN") | ("hi" | "ko" | "ar", _)
        );
        Self { tag, order, hour12 }
    }

    /// Reads the configured locale: `EMAIL_RS_LOCALE`, then the POSIX vars.
    pub(crate) fn from_env() -> Self {
        ["EMAIL_RS_LOCALE", "LC_ALL", "LC_TIME", "LANG"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.trim().is_empty())
            .map(|value| Self::parse(&value))
            .unwrap_or_default()
    }

    /// Text direction of the UI language.
    pub(crate) fn direction(&self) -> TextDirection {
        match language(&self.tag).to_ascii_lowercase().as_str() {
            "ar" | "he" | "iw" | "fa" | "ur" | "ps" | "sd" | "yi" | "dv" | "ug" => {
                TextDirection::Rtl
            }
            _ => TextDirection::Ltr,
        }
    }

    pub(crate) fn is_rtl(&self) -> bool {
        self.direction() == TextDirection::Rtl
    }

    pub(crate) fn time<Tz: TimeZone>(&self, value: &DateTime<Tz>) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        if self.hour12 {
            value.format("%-I:%M %p").to_string()
        } else {
            value.format("%H:%M").to_string()
        }
    }

    pub(crate) fn hour_label(&self, hour: u32) -> String {
        if !self.hour12 {
            return format!("{hour:02}:00");
        }
        match hour {
            0 => "12 AM".to_string(),
            1..=11 => format!("{hour} AM"),
            12 => "12 PM".to_string(),
            _ => format!("{} PM", hour - 12),
        }
    }

    /// Month and day without year: `Jan 5`, `5 Jan` or `01-05`.
    pub(crate) fn short_date<Tz: TimeZone>(&self, value: &DateTime<Tz>) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        match self.order {
            DateOrder::MonthDayYear => value.format("%b %-d").to_string(),
            DateOrder::DayMonthYear => value.format("%-d %b").to_string(),
            DateOrder::YearMonthDay => value.format("%m-%d").to_string(),
        }
    }

    /// Full date: `Jan 5, 2026`, `5 Jan 2026` or `2026-01-05`.
    pub(crate) fn date<Tz: TimeZone>(&self, value: &DateTime<Tz>) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        match self.order {
            DateOrder::MonthDayYear => value.format("%b %-d, %Y").to_string(),
            DateOrder::DayMonthYear => value.format("%-d %b %Y").to_string(),
            DateOrder::YearMonthDay => value.format("%Y-%m-%d").to_string(),
        }
    }

    /// Long date with weekday: `Monday, January 5, 2026` and equivalents.
    pub(crate) fn long_date<Tz: TimeZone>(&self, value: &DateTime<Tz>) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        match self.order {
            DateOrder::MonthDayYear => value.format("%A, %B %-d, %Y").to_string(),
            DateOrder::DayMonthYear => value.format("%A %-d %B %Y").to_string(),
            DateOrder::YearMonthDay => value.format("%Y-%m-%d (%A)").to_string(),
        }
    }

    /// Weekday, short date and time: `Mon, Jan 5, 3:04 PM`.
    pub(crate) fn weekday_date_time<Tz: TimeZone>(&self, value: &DateTime<Tz>) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        let date = match self.order {
            DateOrder::MonthDayYear => value.format("%a, %b %-d").to_string(),
            DateOrder::DayMonthYear => value.format("%a %-d %b").to_string(),
            DateOrder::YearMonthDay => value.format("%m-%d (%a)").to_string(),
        };
        format!("{date}, {}", self.time(value))
    }

    /// Short date and time: `Jan 5, 3:04 PM`.
    pub(crate) fn date_time<Tz: TimeZone>(&self, value: &DateTime<Tz>) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        format!("{}, {}", self.short_date(value), self.time(value))
    }

    /// Message-list label relative to `now`: the time for today, the short
    /// date this year, the full date otherwise.
    pub(crate) fn message_list_date<Tz: TimeZone>(
        &self,
        value: &DateTime<Tz>,
        now: &DateTime<Tz>,
    ) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        if value.date_naive() == now.date_naive() {
            self.time(value)
        } else if value.year() == now.year() {
            self.short_date(value)
        } else {
            self.date(value)
        }
    }

    /// Reading-pane header: full date and time, `Jan 5, 2026, 3:04 PM`.
    pub(crate) fn header_date_time<Tz: TimeZone>(&self, value: &DateTime<Tz>) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        format!("{}, {}", self.date(value), self.time(value))
    }
}

pub(crate) fn current_locale() -> &'static Locale {
    static LOCALE: OnceLock<Locale> = OnceLock::new();
    // Unit tests pin en-US so their expectations do not depend on the host.
    LOCALE.get_or_init(|| {
        if cfg!(test) {
            Locale::default()
        } else {
            Locale::from_env()
        }
    })
}

/// True when the active UI locale lays out right to left.
pub(crate) fn ui_is_rtl() -> bool {
    current_locale().is_rtl()
}

fn parse_local(value: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(value.trim())
        .ok()
        .map(|parsed| parsed.with_timezone(&Local))
}

/// Message-list date for an RFC 3339 string; unparsable values pass through.
pub(crate) fn message_list_date_label(value: Option<&str>) -> String {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return t(Msg::NoDate);
    };
    parse_local(value)
        .map(|date| current_locale().message_list_date(&date, &Local::now()))
        .unwrap_or_else(|| value.to_string())
}

/// Reading-pane date for an RFC 3339 string; unparsable values pass through.
pub(crate) fn header_date_label(value: Option<&str>) -> String {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return t(Msg::NoDate);
    };
    parse_local(value)
        .map(|date| current_locale().header_date_time(&date))
        .unwrap_or_else(|| value.to_string())
}

// ---------------------------------------------------------------------------
// Mail body dir/lang metadata
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TextDirection {
    Ltr,
    Rtl,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct BodyTextMeta {
    pub(crate) dir: Option<TextDirection>,
    pub(crate) lang: Option<String>,
}

impl BodyTextMeta {
    pub(crate) fn is_rtl(&self) -> bool {
        self.dir == Some(TextDirection::Rtl)
    }

    /// Reads `dir` and `lang` from the outermost elements of an HTML body
    /// (`<html>`, `<body>` or the first block), the first value of each wins.
    pub(crate) fn from_html(html: &str) -> Self {
        let mut meta = Self::default();
        for tag in html.split('<').skip(1).take(8) {
            let tag = tag.split('>').next().unwrap_or_default();
            if tag.starts_with(['/', '!', '?']) {
                continue;
            }
            if meta.dir.is_none() {
                meta.dir =
                    attribute(tag, "dir").and_then(|dir| match dir.to_ascii_lowercase().as_str() {
                        "rtl" => Some(TextDirection::Rtl),
                        "ltr" => Some(TextDirection::Ltr),
                        _ => None,
                    });
            }
            if meta.lang.is_none() {
                meta.lang = attribute(tag, "lang").filter(|lang| !lang.is_empty());
            }
            if meta.dir.is_some() && meta.lang.is_some() {
                break;
            }
        }
        meta
    }

    /// Infers direction for plain text from the first strong character.
    pub(crate) fn from_plain_text(text: &str) -> Self {
        let dir = text.chars().find_map(|c| {
            if is_rtl_char(c) {
                Some(TextDirection::Rtl)
            } else if c.is_alphabetic() {
                Some(TextDirection::Ltr)
            } else {
                None
            }
        });
        Self { dir, lang: None }
    }

    /// Caption for the reading pane when the body reads right to left.
    pub(crate) fn label(&self) -> Option<String> {
        self.is_rtl().then(|| {
            let lang = self.lang.clone().unwrap_or_else(|| "rtl".to_string());
            t_args(Msg::RightToLeft, Args::new().arg("lang", lang))
        })
    }
}

fn is_rtl_char(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut search = 0;
    while let Some(found) = lower[search..].find(name) {
        let start = search + found;
        search = start + name.len();
        let preceded = lower[..start]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        let rest = lower[search..].trim_start();
        if !preceded || !rest.starts_with('=') {
            continue;
        }
        let offset = tag.len() - rest.len() + 1;
        let value = tag[offset..].trim_start();
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or_default(),
            _ => value.split(char::is_whitespace).next().unwrap_or_default(),
        };
        return Some(value.trim().to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0).unwrap()
    }

    #[test]
    fn every_message_has_english_text() {
        let catalogue = Catalogue::new("en-US");
        for id in Msg::ALL {
            assert!(!catalogue.get(id, &Args::new()).is_empty(), "{id:?}");
        }
    }

    #[test]
    fn plurals_select_zero_one_other() {
        let c = Catalogue::new("en-US");
        let get = |n| c.get(Msg::UnreadMessages, &Args::new().count(n));
        assert_eq!(get(0), "No unread messages");
        assert_eq!(get(1), "1 unread message");
        assert_eq!(get(7), "7 unread messages");
    }

    #[test]
    fn args_are_substituted() {
        let c = Catalogue::new("en-GB");
        let text = c.get(
            Msg::SyncingProgress,
            &Args::new().arg("done", 3).arg("total", 10),
        );
        assert_eq!(text, "Syncing 3 of 10");
    }

    const LOCALES: [&str; 5] = ["de", "fr", "es", "ar", "he"];

    #[test]
    fn unknown_locale_falls_back_to_english() {
        let c = Catalogue::new("xx-XX");
        assert_eq!(c.locale(), "xx-XX");
        assert_eq!(c.get(Msg::SignIn, &Args::new()), "Sign in");
        let fr = Catalogue::new("fr-FR");
        assert_eq!(fr.get(Msg::SignIn, &Args::new()), "Se connecter");
    }

    #[test]
    fn every_message_is_translated_in_every_locale() {
        for loc in LOCALES {
            let c = Catalogue::new(loc);
            for id in Msg::ALL {
                assert!(!c.get(id, &Args::new()).is_empty(), "{loc} {id:?}");
                let translated = c.localized(id).expect("locale supported");
                let source = english(id);
                assert!(!translated.other.is_empty(), "{loc} {id:?}");
                assert_eq!(
                    translated.one.is_some(),
                    source.one.is_some(),
                    "{loc} {id:?}"
                );
                assert_eq!(
                    translated.zero.is_some(),
                    source.zero.is_some(),
                    "{loc} {id:?}"
                );
            }
            let en = Catalogue::new("en-US");
            assert_ne!(
                c.get(Msg::SignIn, &Args::new()),
                en.get(Msg::SignIn, &Args::new())
            );
        }
    }

    #[test]
    fn placeholders_are_preserved_in_every_locale() {
        for loc in LOCALES {
            let c = Catalogue::new(loc);
            for id in Msg::ALL {
                let source = english(id);
                let translated = c.localized(id).expect("locale supported");
                let pairs = [
                    (Some(source.other), Some(translated.other)),
                    (source.one, translated.one),
                    (source.zero, translated.zero),
                ];
                for (src, tr) in pairs {
                    let (src, tr) = (src.unwrap_or(""), tr.unwrap_or(""));
                    for ph in ["{count}", "{done}", "{total}", "{lang}"] {
                        if src.contains(ph) {
                            assert!(tr.contains(ph), "{loc} {id:?} {ph}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn plurals_work_in_every_locale() {
        for loc in LOCALES {
            let c = Catalogue::new(loc);
            let get = |n| c.get(Msg::UnreadMessages, &Args::new().count(n));
            assert!(get(7).contains('7'), "{loc}");
            assert!(get(1).contains('1') || loc == "he", "{loc}");
            assert_ne!(get(0), get(7), "{loc}");
            assert_ne!(get(1), get(7), "{loc}");
        }
        let de = Catalogue::new("de-DE");
        let one = de.get(Msg::UnreadMessages, &Args::new().count(1));
        assert_eq!(one, "1 ungelesene Nachricht");
        let progress = Catalogue::new("fr").get(
            Msg::SyncingProgress,
            &Args::new().arg("done", 3).arg("total", 10),
        );
        assert_eq!(progress, "Synchronisation 3 sur 10");
    }

    #[test]
    fn locale_direction_and_rtl_helpers() {
        for tag in ["ar", "ar-EG", "he_IL.UTF-8", "fa-IR", "ur"] {
            let l = Locale::parse(tag);
            assert!(l.is_rtl(), "{tag}");
            assert_eq!(l.direction(), TextDirection::Rtl);
        }
        for tag in ["en-US", "de-DE", "fr", "es-MX", "ja"] {
            assert!(!Locale::parse(tag).is_rtl(), "{tag}");
        }
        assert!(!ui_is_rtl(), "tests pin en-US");
    }

    #[test]
    fn locale_parses_posix_and_bcp47() {
        assert_eq!(Locale::parse("en_GB.UTF-8").tag, "en-GB");
        assert_eq!(Locale::parse("C").tag, "en-US");
        assert_eq!(Locale::parse("en-US").order, DateOrder::MonthDayYear);
        assert_eq!(Locale::parse("en_AU").order, DateOrder::DayMonthYear);
        assert_eq!(Locale::parse("sv-SE").order, DateOrder::YearMonthDay);
        assert!(Locale::parse("en-US").hour12);
        assert!(Locale::parse("en-AU").hour12);
        assert!(!Locale::parse("en-GB").hour12);
        assert!(!Locale::parse("de_DE.UTF-8").hour12);
    }

    #[test]
    fn dates_follow_locale_order() {
        let value = at(2026, 1, 5, 15, 4);
        let us = Locale::parse("en-US");
        let gb = Locale::parse("en-GB");
        let iso = Locale::parse("sv-SE");
        assert_eq!(us.date(&value), "Jan 5, 2026");
        assert_eq!(gb.date(&value), "5 Jan 2026");
        assert_eq!(iso.date(&value), "2026-01-05");
        assert_eq!(us.short_date(&value), "Jan 5");
        assert_eq!(gb.short_date(&value), "5 Jan");
        assert_eq!(us.long_date(&value), "Monday, January 5, 2026");
        assert_eq!(gb.long_date(&value), "Monday 5 January 2026");
    }

    #[test]
    fn times_follow_locale_clock() {
        let value = at(2026, 1, 5, 15, 4);
        assert_eq!(Locale::parse("en-US").time(&value), "3:04 PM");
        assert_eq!(Locale::parse("en-GB").time(&value), "15:04");
        assert_eq!(Locale::parse("en-US").hour_label(0), "12 AM");
        assert_eq!(Locale::parse("en-US").hour_label(13), "1 PM");
        assert_eq!(Locale::parse("de-DE").hour_label(13), "13:00");
        assert_eq!(
            Locale::parse("en-GB").weekday_date_time(&value),
            "Mon 5 Jan, 15:04"
        );
    }

    #[test]
    fn message_list_date_is_relative_to_now() {
        let us = Locale::parse("en-US");
        let now = at(2026, 3, 10, 18, 0);
        assert_eq!(
            us.message_list_date(&at(2026, 3, 10, 9, 30), &now),
            "9:30 AM"
        );
        assert_eq!(us.message_list_date(&at(2026, 1, 5, 9, 30), &now), "Jan 5");
        assert_eq!(
            us.message_list_date(&at(2025, 12, 24, 9, 30), &now),
            "Dec 24, 2025"
        );
    }

    #[test]
    fn date_labels_handle_missing_and_invalid_values() {
        assert_eq!(message_list_date_label(None), "No date");
        assert_eq!(header_date_label(Some("  ")), "No date");
        assert_eq!(message_list_date_label(Some("yesterday")), "yesterday");
        assert!(!header_date_label(Some("2026-01-05T15:04:00Z")).is_empty());
    }

    #[test]
    fn body_meta_reads_dir_and_lang() {
        let meta = BodyTextMeta::from_html(r#"<html lang="ar"><body DIR='rtl'><p>مرحبا</p>"#);
        assert_eq!(meta.dir, Some(TextDirection::Rtl));
        assert_eq!(meta.lang.as_deref(), Some("ar"));
        assert_eq!(meta.label().as_deref(), Some("Right-to-left (ar)"));

        let meta = BodyTextMeta::from_html(r#"<div dir=ltr xml:lang="en">hi</div>"#);
        assert_eq!(meta.dir, Some(TextDirection::Ltr));
        assert_eq!(meta.lang, None);
        assert_eq!(meta.label(), None);

        let meta = BodyTextMeta::from_html(r#"<div data-dir="rtl" title="x">hi</div>"#);
        assert_eq!(meta, BodyTextMeta::default());
    }

    #[test]
    fn plain_text_direction_uses_first_strong_char() {
        assert!(BodyTextMeta::from_plain_text("  12 שלום world").is_rtl());
        assert!(!BodyTextMeta::from_plain_text("Hello שלום").is_rtl());
        assert_eq!(BodyTextMeta::from_plain_text("123").dir, None);
    }
}
