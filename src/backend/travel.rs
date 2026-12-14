//! Travel mode: structured trip data → standalone HTML page.
//!
//! The web chat's travel mode has the model emit a [`TripData`] JSON block
//! (`[TRIP_DATA]…[/TRIP_DATA]`). The client posts that JSON to
//! `/api/travel/render`, where serde validates it and [`render_trip_html`]
//! fills `travel_template.html` — a neutral, self-contained page with an
//! optional Leaflet map and Open-Meteo weather widget (when coordinates are
//! present). No password gate, no storage: the page is downloaded by the
//! user, who hosts it wherever they want.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// A complete trip, as produced by the model.
///
/// Every field except `title` is optional: missing/unknown JSON fields fall
/// back to defaults so a slightly-off model output still renders.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TripData {
    /// Page title (e.g. "Rome"). Required, non-empty after trimming.
    #[serde(default)]
    pub title: String,
    /// Line under the title (e.g. "Antoine & Flavie · 8–12 november 2026").
    #[serde(default)]
    pub subtitle: String,
    /// Conversation language (ISO-639-1, e.g. "fr"); selects section labels.
    #[serde(default)]
    pub lang: String,
    /// Destination center in decimal degrees — enables map + weather.
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    #[serde(default)]
    pub flights: Vec<Flight>,
    #[serde(default)]
    pub hotel: Option<Hotel>,
    #[serde(default)]
    pub reservations: Vec<Reservation>,
    #[serde(default)]
    pub days: Vec<TripDay>,
    /// Paid "gems" worth the money.
    #[serde(default)]
    pub gems: Vec<Gem>,
    /// Rainy-day alternatives.
    #[serde(default)]
    pub plan_b: Vec<String>,
    /// Off-the-beaten-path suggestions.
    #[serde(default)]
    pub offbeat: Vec<String>,
    #[serde(default)]
    pub practical: Vec<PracticalItem>,
    /// Optional raw HTML appended verbatim at the end (escape hatch for
    /// anything the structured sections cannot express).
    #[serde(default)]
    pub free_section: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Flight {
    pub date: String,
    pub from: String,
    pub to: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hotel {
    pub name: String,
    pub note: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reservation {
    pub what: String,
    pub when: String,
    pub code: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TripDay {
    pub date: String,
    pub title: String,
    /// Marker color for the map polyline (hex, e.g. "#7c3548").
    pub color: Option<String>,
    pub items: Vec<DayItem>,
    /// Free-text notes for the day.
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DayItem {
    pub time: Option<String>,
    pub what: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub note: Option<String>,
    /// True for paid activities ("pépites payantes" style flag).
    pub paid: bool,
    /// Transport + rough duration from the previous stop (first item of a
    /// day: from the hotel). Rendered as a connector row in the timeline.
    pub travel: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gem {
    pub what: String,
    pub why: String,
    pub price: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PracticalItem {
    pub topic: String,
    pub text: String,
}

impl TripData {
    /// Validate and normalize: reject an empty title, drop unusable
    /// coordinate pairs (out of range or half-specified).
    pub fn validate(&mut self) -> Result<()> {
        self.title = self.title.trim().to_string();
        if self.title.is_empty() {
            bail!("trip title is empty");
        }
        self.subtitle = self.subtitle.trim().to_string();
        fix_coords(&mut self.lat, &mut self.lon);
        if let Some(h) = &mut self.hotel {
            fix_coords(&mut h.lat, &mut h.lon);
        }
        for d in &mut self.days {
            for it in &mut d.items {
                fix_coords(&mut it.lat, &mut it.lon);
                if let Some(t) = &it.travel {
                    let t = t.trim();
                    it.travel = if t.is_empty() { None } else { Some(t.to_string()) };
                }
            }
            // Only accept #rgb/#rrggbb colors to keep the map script safe.
            if let Some(c) = &d.color {
                let ok = c.starts_with('#')
                    && (c.len() == 4 || c.len() == 7)
                    && c[1..].chars().all(|ch| ch.is_ascii_hexdigit());
                if !ok {
                    d.color = None;
                }
            }
        }
        Ok(())
    }
}

/// Keep coordinate pairs consistent: both present and in range, or none.
fn fix_coords(lat: &mut Option<f64>, lon: &mut Option<f64>) {
    let ok = match (*lat, *lon) {
        (Some(a), Some(b)) => (-90.0..=90.0).contains(&a) && (-180.0..=180.0).contains(&b),
        _ => false,
    };
    if !ok {
        *lat = None;
        *lon = None;
    }
}

/// Minimum-privilege HTML escaping for text interpolated into the page.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Section labels per language (page language follows the conversation).
fn label(lang: &str, key: &str) -> &'static str {
    let l = lang.to_lowercase();
    let l2 = &l[..l.len().min(2)];
    match (l2, key) {
        ("fr", "flights") => "Nos vols",
        ("fr", "hotel") => "Notre hôtel",
        ("fr", "map") => "Notre carte",
        ("fr", "reservations") => "Réservations",
        ("fr", "days") => "Jour après jour",
        ("fr", "gems") => "Pépites à ne pas manquer",
        ("fr", "plan_b") => "Plan B",
        ("fr", "offbeat") => "Hors des sentiers battus",
        ("fr", "practical") => "Infos pratiques",
        ("fr", "weather") => "Météo",
        ("fr", "maps") => "Ouvrir dans Google Maps",
        ("fr", "day") => "Jour",
        ("it", "flights") => "I nostri voli",
        ("it", "hotel") => "Il nostro hotel",
        ("it", "map") => "La nostra mappa",
        ("it", "reservations") => "Prenotazioni",
        ("it", "days") => "Giorno per giorno",
        ("it", "gems") => "Perle da non perdere",
        ("it", "plan_b") => "Piano B",
        ("it", "offbeat") => "Fuori dalle rotte turistiche",
        ("it", "practical") => "Info pratiche",
        ("it", "weather") => "Meteo",
        ("it", "maps") => "Apri in Google Maps",
        ("it", "day") => "Giorno",
        ("de", "flights") => "Unsere Flüge",
        ("de", "hotel") => "Unser Hotel",
        ("de", "map") => "Unsere Karte",
        ("de", "reservations") => "Reservierungen",
        ("de", "days") => "Tag für Tag",
        ("de", "gems") => "Perlen, die sich lohnen",
        ("de", "plan_b") => "Plan B",
        ("de", "offbeat") => "Abseits der Touristenpfade",
        ("de", "practical") => "Praktische Infos",
        ("de", "weather") => "Wetter",
        ("de", "maps") => "In Google Maps öffnen",
        ("de", "day") => "Tag",
        _ => match key {
            "flights" => "Flights",
            "hotel" => "Hotel",
            "map" => "Map",
            "reservations" => "Reservations",
            "days" => "Day by day",
            "gems" => "Hidden gems",
            "plan_b" => "Plan B",
            "offbeat" => "Off the beaten path",
            "practical" => "Practical info",
            "weather" => "Weather",
            "maps" => "Open in Google Maps",
            "day" => "Day",
            _ => "",
        },
    }
}

/// Wrap content in a `<section>` with a stable anchor id; returns an empty
/// string when there is nothing to show (sections are omitted entirely,
/// never left blank).
fn section(id: &str, title: &str, inner: &str) -> String {
    if inner.trim().is_empty() {
        return String::new();
    }
    format!(
        "<section class=\"card\" id=\"sec-{}\"><h2>{}</h2>{}</section>",
        id,
        esc(title),
        inner
    )
}

fn li(items: &[String]) -> String {
    items
        .iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("<li>{}</li>", esc(s)))
        .collect::<Vec<_>>()
        .join("")
}

/// Percent-encode a URL query value (minimal, UTF-8 safe: keeps only the
/// unreserved characters, encodes everything else including multi-byte).
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Small 🗺 link to a Google Maps search — turns museums, monuments and
/// hotels into tap-to-open places. Uses exact coordinates when available,
/// otherwise a "name + destination" text search. Plain hyperlink: no API,
/// no usage policy involved.
fn maps_link(lang: &str, query: &str) -> String {
    format!(
        " <a class=\"maplink\" href=\"https://www.google.com/maps/search/?api=1&amp;query={}\" target=\"_blank\" rel=\"noopener\" title=\"{}\">🗺</a>",
        pct_encode(query),
        esc(label(lang, "maps"))
    )
}

fn render_flights(trip: &TripData) -> String {
    let rows: Vec<String> = trip
        .flights
        .iter()
        .filter(|f| !f.from.is_empty() || !f.to.is_empty())
        .map(|f| {
            let mut s = format!("<li><b>{}</b>", esc(&f.date));
            if !f.from.is_empty() || !f.to.is_empty() {
                s.push_str(&format!(" <span>{}</span>", esc(&format!("{} → {}", f.from, f.to))));
            }
            if !f.note.is_empty() {
                s.push_str(&format!(" <span class=\"note\">{}</span>", esc(&f.note)));
            }
            s.push_str("</li>");
            s
        })
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    format!("<ul class=\"rows\">{}</ul>", rows.join(""))
}

fn render_hotel(trip: &TripData) -> String {
    match &trip.hotel {
        Some(h) if !h.name.trim().is_empty() || !h.note.trim().is_empty() => {
            let mut s = String::new();
            if !h.name.trim().is_empty() {
                let q = format!("{} {}", h.name, trip.title);
                s.push_str(&format!(
                    "<p class=\"hotel-name\">{}{}</p>",
                    esc(&h.name),
                    maps_link(&trip.lang, &q)
                ));
            }
            if !h.note.trim().is_empty() {
                s.push_str(&format!("<p>{}</p>", esc(&h.note)));
            }
            s
        }
        _ => String::new(),
    }
}

fn render_reservations(trip: &TripData) -> String {
    let rows: Vec<String> = trip
        .reservations
        .iter()
        .filter(|r| !r.what.is_empty())
        .map(|r| {
            let mut s = format!("<li><b>{}</b>", esc(&r.what));
            if !r.when.is_empty() {
                s.push_str(&format!(" — {}", esc(&r.when)));
            }
            if !r.code.is_empty() {
                s.push_str(&format!(
                    " <span class=\"code\">{}</span>",
                    esc(&r.code)
                ));
            }
            if !r.note.is_empty() {
                s.push_str(&format!(" <span class=\"note\">{}</span>", esc(&r.note)));
            }
            s.push_str("</li>");
            s
        })
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    format!("<ul class=\"rows\">{}</ul>", rows.join(""))
}

fn render_days(trip: &TripData) -> String {
    let mut out = String::new();
    for (i, d) in trip.days.iter().enumerate() {
        if d.title.is_empty() && d.items.is_empty() && d.notes.is_empty() {
            continue;
        }
        // Per-day accent color: the model's pick (validated #rgb/#rrggbb) or
        // the palette fallback — same order as the map markers.
        let color = d
            .color
            .clone()
            .unwrap_or_else(|| PALETTE[i % PALETTE.len()].to_string());
        out.push_str(&format!("<div class=\"day\" style=\"--day-color:{}\">", color));
        let mut head = String::from("<h3>");
        if !d.title.is_empty() {
            head.push_str(&format!("<span class=\"day-title\">{}</span>", esc(&d.title)));
        }
        if !d.date.is_empty() {
            head.push_str(&format!("<span class=\"day-date\">{}</span>", esc(&d.date)));
        }
        head.push_str("</h3>");
        out.push_str(&head);
        if !d.items.is_empty() {
            out.push_str("<ul class=\"items\">");
            for it in &d.items {
                if it.what.is_empty() {
                    continue;
                }
                // Connector row: how to get here from the previous stop.
                if let Some(tr) = &it.travel {
                    out.push_str(&format!("<li class=\"travel-conn\">{}</li>", esc(tr)));
                }
                out.push_str("<li>");
                // Time column always rendered (empty when absent) to keep
                // the timeline aligned.
                let time = it.time.as_deref().unwrap_or("");
                out.push_str(&format!("<span class=\"time\">{}</span>", esc(time)));
                out.push_str("<span class=\"what\">");
                out.push_str(&esc(&it.what));
                if it.paid {
                    out.push_str(" <span class=\"paid\">€</span>");
                }
                // 🗺 link: exact coordinates when known, else "name + destination".
                let query = match (it.lat, it.lon) {
                    (Some(a), Some(b)) => format!("{a},{b}"),
                    _ => format!("{} {}", it.what, trip.title),
                };
                out.push_str(&maps_link(&trip.lang, &query));
                if let Some(note) = &it.note
                    && !note.is_empty()
                {
                    out.push_str(&format!(
                        " <span class=\"note\">{}</span>",
                        esc(note)
                    ));
                }
                out.push_str("</span></li>");
            }
            out.push_str("</ul>");
        }
        if !d.notes.is_empty() {
            out.push_str(&format!("<p class=\"day-notes\">{}</p>", esc(&d.notes)));
        }
        out.push_str("</div>");
    }
    out
}

fn render_gems(trip: &TripData) -> String {
    let rows: Vec<String> = trip
        .gems
        .iter()
        .filter(|g| !g.what.is_empty())
        .map(|g| {
            let mut s = format!(
                "<li><b>{}</b>{}",
                esc(&g.what),
                maps_link(&trip.lang, &format!("{} {}", g.what, trip.title))
            );
            if !g.why.is_empty() {
                s.push_str(&format!(" — {}", esc(&g.why)));
            }
            if !g.price.is_empty() {
                s.push_str(&format!(
                    " <span class=\"code\">{}</span>",
                    esc(&g.price)
                ));
            }
            s.push_str("</li>");
            s
        })
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    format!("<div class=\"gems\"><ul>{}</ul></div>", rows.join(""))
}

fn render_practical(trip: &TripData) -> String {
    let rows: Vec<String> = trip
        .practical
        .iter()
        .filter(|p| !p.text.is_empty())
        .map(|p| {
            let mut s = String::new();
            if !p.topic.is_empty() {
                s.push_str(&format!("<li><b>{}</b>: ", esc(&p.topic)));
            } else {
                s.push_str("<li>");
            }
            s.push_str(&esc(&p.text));
            s.push_str("</li>");
            s
        })
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    format!("<ul>{}</ul>", rows.join(""))
}

/// Map/day accent palette (model-provided colors take precedence).
const PALETTE: [&str; 6] = ["#2563eb", "#dc2626", "#16a34a", "#d97706", "#7c3aed", "#0891b2"];

/// Map + weather payload for the template script: `null` when the trip has
/// no usable center coordinates, otherwise `{center:[lat,lon], points:[…]}`.
fn build_map_json(trip: &TripData) -> String {
    let (Some(lat), Some(lon)) = (trip.lat, trip.lon) else {
        return "null".to_string();
    };
    let mut points = Vec::new();
    if let Some(h) = &trip.hotel
        && let (Some(hlat), Some(hlon)) = (h.lat, h.lon)
    {
        points.push(serde_json::json!({
            "lat": hlat, "lon": hlon, "label": h.name, "kind": "hotel"
        }));
    }
    let palette = PALETTE;
    for (i, d) in trip.days.iter().enumerate() {
        let color = d
            .color
            .clone()
            .unwrap_or_else(|| palette[i % palette.len()].to_string());
        for it in &d.items {
            if let (Some(ala), Some(alon)) = (it.lat, it.lon) {
                points.push(serde_json::json!({
                    "lat": ala, "lon": alon, "label": it.what, "kind": "stop", "day": i + 1, "color": color
                }));
            }
        }
    }
    serde_json::to_string(&serde_json::json!({
        "center": [lat, lon],
        "dayWord": label(&trip.lang, "day"),
        "points": points,
    }))
    .unwrap_or_else(|_| "null".to_string())
}

/// Render the full standalone HTML page for a (validated) trip.
pub fn render_trip_html(trip: &TripData) -> Result<String> {
    let template = include_str!("travel_template.html");
    let lang = &trip.lang;

    // (anchor id, label, body) — empty bodies are dropped entirely, and
    // the sticky nav only lists the sections that survived.
    let mut sections: Vec<(&str, String, String)> = Vec::new();
    sections.push(("flights", label(lang, "flights").to_string(), render_flights(trip)));
    sections.push(("hotel", label(lang, "hotel").to_string(), render_hotel(trip)));
    if trip.lat.is_some() && trip.lon.is_some() {
        sections.push((
            "map",
            label(lang, "map").to_string(),
            "<div class=\"map-wrap\"><div class=\"map-spinner\"></div><div id=\"trip-map\"></div></div>".to_string(),
        ));
    }
    sections.push(("reservations", label(lang, "reservations").to_string(), render_reservations(trip)));
    sections.push(("days", label(lang, "days").to_string(), render_days(trip)));
    sections.push(("gems", label(lang, "gems").to_string(), render_gems(trip)));
    // String lists: only wrap in <ul> when there is at least one entry —
    // an empty <ul></ul> would count as content and render a blank section.
    let plan_b = li(&trip.plan_b);
    if !plan_b.is_empty() {
        sections.push(("plan_b", label(lang, "plan_b").to_string(), format!("<ul>{plan_b}</ul>")));
    }
    let offbeat = li(&trip.offbeat);
    if !offbeat.is_empty() {
        sections.push(("offbeat", label(lang, "offbeat").to_string(), format!("<ul>{offbeat}</ul>")));
    }
    sections.push(("practical", label(lang, "practical").to_string(), render_practical(trip)));

    let mut content = String::new();
    let mut nav = String::new();
    for (id, title, body) in &sections {
        if body.trim().is_empty() {
            continue;
        }
        content.push_str(&section(id, title, body));
        nav.push_str(&format!("<a href=\"#sec-{}\">{}</a>", id, esc(title)));
    }
    let nav_block = if nav.is_empty() {
        String::new()
    } else {
        format!("<nav>{}</nav>", nav)
    };
    if let Some(free) = &trip.free_section
        && !free.trim().is_empty()
    {
        // Escape hatch: inserted verbatim (the page belongs to the user).
        // HARDENING NOTE: this is raw HTML — if pages are ever shared, a
        // malicious model output could inject <script> tags here. Consider
        // esc()ing it or adding a CSP <meta> tag to the template.
        content.push_str(&format!("<section class=\"card\">{free}</section>"));
    }

    // `lang` attribute: keep it to two ASCII letters, default English.
    let lang_attr: String = {
        let l: String = trip
            .lang
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .take(2)
            .collect();
        if l.len() == 2 { l.to_lowercase() } else { "en".to_string() }
    };
    let subtitle_block = if trip.subtitle.trim().is_empty() {
        String::new()
    } else {
        format!("<p class=\"subtitle\">{}</p>", esc(&trip.subtitle))
    };

    let html = template
        .replace("{{LANG_ATTR}}", &lang_attr)
        .replace("{{TITLE}}", &esc(&trip.title))
        .replace("{{SUBTITLE_BLOCK}}", &subtitle_block)
        .replace("{{NAV_BLOCK}}", &nav_block)
        .replace("{{WEATHER_LABEL}}", &esc(label(lang, "weather")))
        .replace("{{CONTENT}}", &content)
        .replace("{{MAP_JSON}}", &build_map_json(trip));
    Ok(html)
}

/// Filesystem-safe slug for the download filename ("Rome 2026!" → "rome-2026").
pub fn trip_slug(title: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = true;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() || slug.len() < 3 {
        slug = "trip".into();
    }
    if slug.len() > 48 {
        slug.truncate(48);
        while slug.ends_with('-') {
            slug.pop();
        }
    }
    slug
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TripData {
        serde_json::from_str(
            r##"{
            "title": "Rome",
            "subtitle": "Antoine & Flavie",
            "lang": "fr",
            "lat": 41.8946, "lon": 12.4996,
            "flights": [{"date": "8 nov", "from": "CDG", "to": "FCO", "note": "AF1234"}],
            "hotel": {"name": "The Hive", "note": "près du centre", "lat": 41.9, "lon": 12.5},
            "reservations": [{"what": "Uffizi", "when": "9 nov 09:00", "code": "ABC123"}],
            "days": [{
                "date": "2026-11-08", "title": "Arrivée", "color": "#7c3548",
                "items": [
                    {"time": "09:00", "what": "Colisée", "lat": 41.89, "lon": 12.49, "paid": true},
                    {"what": "Dîner", "note": "trattoria"}
                ],
                "notes": "journée calme"
            }],
            "gems": [{"what": "Chef table", "why": "vue sur le dôme", "price": "90€"}],
            "planB": ["Musée Vatican (couvert)"],
            "offbeat": ["Quartier San Giovanni"],
            "practical": [{"topic": "Transport", "text": "métro B line"}]
        }"##,
        )
        .unwrap()
    }

    #[test]
    fn renders_full_trip() {
        let mut trip = sample();
        trip.validate().unwrap();
        let html = render_trip_html(&trip).unwrap();
        assert!(html.contains("<title>Rome</title>") || html.contains("Rome"));
        assert!(html.contains("Nos vols")); // fr labels
        assert!(html.contains("The Hive"));
        assert!(html.contains("Colisée"));
        assert!(html.contains("ABC123"));
        assert!(html.contains("Musée Vatican"));
        assert!(html.contains("trip-map"));
        assert!(html.contains("map-spinner")); // loading indicator
        assert!(html.contains("weather-pulse")); // weather loading indicator
        assert!(html.contains("<nav>")); // sticky section nav
        assert!(html.contains("id=\"sec-days\""));
        assert!(html.contains("--day-color:#7c3548")); // model's day color
        assert!(html.contains("\"center\":[41.8946,12.4996]") || html.contains("center"));
        assert!(!html.contains("{{")); // all placeholders replaced
    }

    #[test]
    fn empty_sections_are_omitted() {
        let trip = TripData {
            title: "Test".into(),
            ..Default::default()
        };
        let mut trip = trip;
        trip.validate().unwrap();
        let html = render_trip_html(&trip).unwrap();
        assert!(!html.contains("Flights"));
        assert!(!html.contains("<div id=\"trip-map\">"));
        assert!(!html.contains("<nav>")); // no sections → no nav
        assert!(html.contains("Test"));
    }

    #[test]
    fn empty_title_rejected() {
        let mut trip = TripData {
            title: "   ".into(),
            ..Default::default()
        };
        assert!(trip.validate().is_err());
    }

    #[test]
    fn bad_coords_dropped() {
        let mut trip = sample();
        trip.lat = Some(999.0);
        trip.lon = None;
        trip.validate().unwrap();
        assert!(trip.lat.is_none() && trip.lon.is_none());
        let html = render_trip_html(&trip).unwrap();
        assert!(!html.contains("<div id=\"trip-map\">"));
    }

    #[test]
    fn html_injected_is_escaped() {
        let mut trip = TripData {
            title: "<script>alert(1)</script>".into(),
            ..Default::default()
        };
        trip.validate().unwrap();
        let html = render_trip_html(&trip).unwrap();
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn missing_and_unknown_fields_tolerated() {
        let trip: TripData = serde_json::from_str(
            r#"{"title":"X","whatever":42,"days":[{"date":"d1"}]}"#,
        )
        .unwrap();
        assert_eq!(trip.title, "X");
        assert_eq!(trip.days.len(), 1);
        assert!(trip.days[0].items.is_empty());
    }

    #[test]
    fn slug_generation() {
        assert_eq!(trip_slug("Rome 2026!"), "rome-2026");
        assert_eq!(trip_slug("  !!  "), "trip");
        assert_eq!(trip_slug("Été"), "trip"); // non-ASCII stripped → fallback
    }

    #[test]
    fn bad_day_color_dropped() {
        let mut trip = sample();
        trip.days[0].color = Some("red;evil".into());
        trip.validate().unwrap();
        assert!(trip.days[0].color.is_none());
        trip.days[0].color = Some("#abc".into());
        trip.validate().unwrap();
        assert_eq!(trip.days[0].color.as_deref(), Some("#abc"));
    }

    #[test]
    fn travel_connectors_rendered_and_escaped() {
        let mut trip = sample();
        trip.days[0].items[0].travel = Some("depuis l'hôtel, métro B 15 min".into());
        trip.days[0].items[1].travel = Some("à pied 10 min".into());
        trip.validate().unwrap();
        let html = render_trip_html(&trip).unwrap();
        // One connector per item that has a travel note.
        assert_eq!(html.matches("class=\"travel-conn\"").count(), 2);
        assert!(html.contains("métro B 15 min"));
        assert!(html.contains("à pied 10 min"));
        // Whitespace-only travel is dropped; HTML in travel is escaped.
        let mut trip2 = sample();
        trip2.days[0].items[0].travel = Some("   ".into());
        trip2.days[0].items[1].travel = Some("<b>x</b> <script>y</script>".into());
        trip2.validate().unwrap();
        assert!(trip2.days[0].items[0].travel.is_none());
        let html2 = render_trip_html(&trip2).unwrap();
        assert_eq!(html2.matches("class=\"travel-conn\"").count(), 1);
        assert!(html2.contains("&lt;b&gt;x&lt;/b&gt;"));
        assert!(!html2.contains("<script>y</script>"));
    }

    #[test]
    fn place_links_and_carto_tiles() {
        let mut trip = sample();
        trip.validate().unwrap();
        let html = render_trip_html(&trip).unwrap();
        // 🗺 links: Colisée (coords), Dîner (name search), gem, hotel = 4
        assert_eq!(html.matches("class=\"maplink\"").count(), 4);
        assert!(html.contains("google.com/maps/search/?api=1&amp;query=41.89%2C12.49"));
        assert!(html.contains("query=The%20Hive%20Rome"));
        // CARTO Voyager primary (no Referer needed); OSM canonical as last-resort
        // fallback (the JS switches providers on consecutive tile errors).
        assert!(html.contains("basemaps.cartocdn.com/rastertiles/voyager/"));
        assert!(html.contains("tile.openstreetmap.org/{z}"));
        assert!(html.contains("carto.com/attributions"));
        // localized popup day word in the map payload
        assert!(html.contains("\"dayWord\":\"Jour\""));
    }
}