//! Names of months and days for dfdl:calendarLanguage, from the CLDR data that ICU uses.
//! A language that is not listed here uses the English names.

/// The names of one language. Month lists start with January, day lists with Sunday.
pub struct Names {
    /// Names in a date, such as "MMMM" in "d MMMM yyyy" (format context).
    pub months: [&'static str; 12],
    pub months_short: [&'static str; 12],
    /// Names on their own (stand-alone context), which are only read. Some languages
    /// inflect month names in a date, so these can differ from the names in a date.
    pub standalone_months: [&'static str; 12],
    pub standalone_months_short: [&'static str; 12],
    pub days: [&'static str; 7],
    pub days_short: [&'static str; 7],
    /// The shortest day names, which are only read.
    pub days_min: [&'static str; 7],
}

impl Names {
    /// The month names that a parser accepts. The index modulo 12 is the month minus 1.
    pub fn month_candidates(&self) -> impl Iterator<Item = &'static str> {
        [self.months, self.months_short, self.standalone_months, self.standalone_months_short].into_iter().flatten()
    }

    /// The day names that a parser accepts. The index modulo 7 is the day minus 1, from Sunday.
    pub fn day_candidates(&self) -> impl Iterator<Item = &'static str> {
        [self.days, self.days_short, self.days_min].into_iter().flatten()
    }
}

/// The names for a Unicode language identifier such as "de-1996" or "es_MX".
pub fn names(language: &str) -> &'static Names {
    let primary = language.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    match primary.as_str() {
        "de" => &DE,
        "es" => &ES,
        "fr" => &FR,
        "it" => &IT,
        "ru" => &RU,
        _ => &EN,
    }
}

const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const EN_MONTHS_SHORT: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

static EN: Names = Names {
    months: EN_MONTHS,
    months_short: EN_MONTHS_SHORT,
    standalone_months: EN_MONTHS,
    standalone_months_short: EN_MONTHS_SHORT,
    days: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
    days_short: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    days_min: ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"],
};

const DE_MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

static DE: Names = Names {
    months: DE_MONTHS,
    months_short: ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."],
    standalone_months: DE_MONTHS,
    standalone_months_short: ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
    days: ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"],
    days_short: ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."],
    days_min: ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
};

const ES_MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const ES_MONTHS_SHORT: [&str; 12] =
    ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];

static ES: Names = Names {
    months: ES_MONTHS,
    months_short: ES_MONTHS_SHORT,
    standalone_months: ES_MONTHS,
    standalone_months_short: ES_MONTHS_SHORT,
    days: ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"],
    days_short: ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
    days_min: ["DO", "LU", "MA", "MI", "JU", "VI", "SA"],
};

const FR_MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];
const FR_MONTHS_SHORT: [&str; 12] =
    ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];

static FR: Names = Names {
    months: FR_MONTHS,
    months_short: FR_MONTHS_SHORT,
    standalone_months: FR_MONTHS,
    standalone_months_short: FR_MONTHS_SHORT,
    days: ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"],
    days_short: ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
    days_min: ["di", "lu", "ma", "me", "je", "ve", "sa"],
};

const IT_MONTHS: [&str; 12] = [
    "gennaio",
    "febbraio",
    "marzo",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "agosto",
    "settembre",
    "ottobre",
    "novembre",
    "dicembre",
];
const IT_MONTHS_SHORT: [&str; 12] =
    ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];

static IT: Names = Names {
    months: IT_MONTHS,
    months_short: IT_MONTHS_SHORT,
    standalone_months: IT_MONTHS,
    standalone_months_short: IT_MONTHS_SHORT,
    days: ["domenica", "lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato"],
    days_short: ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
    days_min: ["do", "lu", "ma", "me", "gi", "ve", "sa"],
};

static RU: Names = Names {
    // Russian month names in a date are in the genitive case.
    months: [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ],
    months_short: ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."],
    standalone_months: [
        "январь",
        "февраль",
        "март",
        "апрель",
        "май",
        "июнь",
        "июль",
        "август",
        "сентябрь",
        "октябрь",
        "ноябрь",
        "декабрь",
    ],
    standalone_months_short: [
        "янв.",
        "февр.",
        "март",
        "апр.",
        "май",
        "июнь",
        "июль",
        "авг.",
        "сент.",
        "окт.",
        "нояб.",
        "дек.",
    ],
    days: ["воскресенье", "понедельник", "вторник", "среда", "четверг", "пятница", "суббота"],
    days_short: ["вс", "пн", "вт", "ср", "чт", "пт", "сб"],
    days_min: ["вс", "пн", "вт", "ср", "чт", "пт", "сб"],
};
