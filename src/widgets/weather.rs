//! Weather from Open-Meteo (free, no account). Asked only once the user has
//! typed a place; the place's name and position are all that is sent.
//!
//! Chinese place names are answered from a small built-in table so they never
//! depend on the overseas geocoding service, and the last good answer is kept
//! in `data/weather.json` so a dead network shows the saved weather rather
//! than an empty card.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sky::Sky;
use crate::calendar::dates::Day;
use crate::config::TempUnit;
use crate::events::{AppEvent, EventSender};
use crate::log;
use crate::net::{Net, url_encode};

/// Days shown after today.
pub const DAYS: usize = 3;
/// How long a saved answer is worth showing (3 days).
const CACHE_KEEP_S: i64 = 3 * 24 * 3600;
/// Where the last good answer is kept.
const CACHE_FILE: &str = "weather.json";

#[derive(Clone, Debug, PartialEq)]
pub struct DayAhead {
    pub day: Day,
    pub sky: Sky,
    pub high: f32,
    pub low: f32,
}

/// Temperatures are in °C.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The place's own name, as the service spells it.
    pub place: String,
    /// Its country's two letters.
    pub country: String,
    pub now: f32,
    pub feels: f32,
    pub sky: Sky,
    pub words: &'static str,
    pub is_day: bool,
    /// Shown from `data/weather.json` because the service didn't answer.
    pub cached: bool,
    /// Today, then the next `DAYS`.
    pub days: Vec<DayAhead>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoSuchPlace,
    Offline,
}

/// A WMO weather code's picture and words (in English: `tr` where shown).
pub fn describe(code: i64) -> (Sky, &'static str) {
    match code {
        0 => (Sky::Clear, k!("Clear sky")),
        1 => (Sky::Clear, k!("Mostly clear")),
        2 => (Sky::Partly, k!("Partly cloudy")),
        3 => (Sky::Cloudy, k!("Cloudy")),
        45 | 48 => (Sky::Fog, k!("Fog")),
        51..=57 => (Sky::Rain, k!("Drizzle")),
        61 | 63 | 66 => (Sky::Rain, k!("Rain")),
        65 | 67 => (Sky::Rain, k!("Heavy rain")),
        80..=82 => (Sky::Rain, k!("Showers")),
        71..=77 | 85 | 86 => (Sky::Snow, k!("Snow")),
        95..=99 => (Sky::Storm, k!("Thunderstorm")),
        _ => (Sky::Cloudy, k!("Cloudy")),
    }
}

/// "12°", in the user's unit.
pub fn degrees(celsius: f32, fahrenheit: bool) -> String {
    let t = if fahrenheit { celsius * 9.0 / 5.0 + 32.0 } else { celsius };
    // Never "-0°".
    format!("{}°", t.round() as i32)
}

/// "12°C": for the one that stands alone.
pub fn degrees_unit(celsius: f32, fahrenheit: bool) -> String {
    format!("{}{}", degrees(celsius, fahrenheit), if fahrenheit { 'F' } else { 'C' })
}

/// Where people read temperatures in °F.
const FAHRENHEIT: [&str; 12] = ["US", "PR", "GU", "VI", "AS", "MP", "BS", "KY", "LR", "PW", "FM", "MH"];

/// Whether to show °F: as chosen, or as they do in the place's country.
/// (Windows' region says little: many keep it American elsewhere.)
pub fn fahrenheit(unit: TempUnit, country: &str) -> bool {
    match unit {
        TempUnit::Celsius => false,
        TempUnit::Fahrenheit => true,
        TempUnit::Auto => FAHRENHEIT.contains(&country),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Place {
    name: String,
    country: String,
    at: (f64, f64),
}

/// Chinese and English name, country, latitude, longitude. The places people
/// actually type at home, so "长沙" works even with no network at all.
const CITIES: &[(&str, &str, &str, f64, f64)] = &[
    ("北京", "Beijing", "CN", 39.90, 116.41),
    ("上海", "Shanghai", "CN", 31.23, 121.47),
    ("天津", "Tianjin", "CN", 39.13, 117.20),
    ("重庆", "Chongqing", "CN", 29.56, 106.55),
    ("广州", "Guangzhou", "CN", 23.13, 113.26),
    ("深圳", "Shenzhen", "CN", 22.54, 114.06),
    ("成都", "Chengdu", "CN", 30.57, 104.07),
    ("杭州", "Hangzhou", "CN", 30.27, 120.16),
    ("武汉", "Wuhan", "CN", 30.59, 114.31),
    ("西安", "Xi'an", "CN", 34.27, 108.95),
    ("南京", "Nanjing", "CN", 32.06, 118.80),
    ("长沙", "Changsha", "CN", 28.23, 112.94),
    ("郑州", "Zhengzhou", "CN", 34.75, 113.63),
    ("济南", "Jinan", "CN", 36.65, 117.12),
    ("青岛", "Qingdao", "CN", 36.07, 120.38),
    ("苏州", "Suzhou", "CN", 31.30, 120.62),
    ("合肥", "Hefei", "CN", 31.82, 117.23),
    ("福州", "Fuzhou", "CN", 26.07, 119.30),
    ("厦门", "Xiamen", "CN", 24.48, 118.09),
    ("南昌", "Nanchang", "CN", 28.68, 115.86),
    ("昆明", "Kunming", "CN", 25.04, 102.71),
    ("贵阳", "Guiyang", "CN", 26.65, 106.63),
    ("南宁", "Nanning", "CN", 22.82, 108.32),
    ("海口", "Haikou", "CN", 20.04, 110.20),
    ("三亚", "Sanya", "CN", 18.25, 109.51),
    ("太原", "Taiyuan", "CN", 37.87, 112.55),
    ("石家庄", "Shijiazhuang", "CN", 38.04, 114.51),
    ("哈尔滨", "Harbin", "CN", 45.80, 126.53),
    ("长春", "Changchun", "CN", 43.82, 125.32),
    ("沈阳", "Shenyang", "CN", 41.80, 123.43),
    ("大连", "Dalian", "CN", 38.91, 121.61),
    ("兰州", "Lanzhou", "CN", 36.06, 103.83),
    ("西宁", "Xining", "CN", 36.62, 101.78),
    ("银川", "Yinchuan", "CN", 38.49, 106.23),
    ("乌鲁木齐", "Urumqi", "CN", 43.83, 87.62),
    ("拉萨", "Lhasa", "CN", 29.65, 91.13),
    ("呼和浩特", "Hohhot", "CN", 40.84, 111.75),
    ("宁波", "Ningbo", "CN", 29.87, 121.55),
    ("温州", "Wenzhou", "CN", 27.99, 120.70),
    ("无锡", "Wuxi", "CN", 31.49, 120.31),
    ("佛山", "Foshan", "CN", 23.02, 113.12),
    ("东莞", "Dongguan", "CN", 23.02, 113.75),
    ("珠海", "Zhuhai", "CN", 22.27, 113.58),
    ("中山", "Zhongshan", "CN", 22.52, 113.39),
    ("惠州", "Huizhou", "CN", 23.11, 114.42),
    ("汕头", "Shantou", "CN", 23.35, 116.68),
    ("泉州", "Quanzhou", "CN", 24.87, 118.68),
    ("徐州", "Xuzhou", "CN", 34.26, 117.19),
    ("洛阳", "Luoyang", "CN", 34.62, 112.45),
    ("唐山", "Tangshan", "CN", 39.63, 118.18),
    ("烟台", "Yantai", "CN", 37.46, 121.45),
    ("潍坊", "Weifang", "CN", 36.71, 119.16),
    ("襄阳", "Xiangyang", "CN", 32.01, 112.12),
    ("岳阳", "Yueyang", "CN", 29.36, 113.13),
    ("株洲", "Zhuzhou", "CN", 27.83, 113.15),
    ("香港", "Hong Kong", "HK", 22.32, 114.17),
    ("澳门", "Macao", "MO", 22.20, 113.54),
    ("台北", "Taipei", "TW", 25.03, 121.57),
    ("伦敦", "London", "GB", 51.51, -0.13),
    ("东京", "Tokyo", "JP", 35.68, 139.69),
    ("首尔", "Seoul", "KR", 37.57, 126.98),
    ("新加坡", "Singapore", "SG", 1.35, 103.82),
    ("巴黎", "Paris", "FR", 48.86, 2.35),
    ("纽约", "New York", "US", 40.71, -74.01),
    ("洛杉矶", "Los Angeles", "US", 34.05, -118.24),
    ("悉尼", "Sydney", "AU", -33.87, 151.21),
    ("莫斯科", "Moscow", "RU", 55.76, 37.62),
];

/// A place typed in Chinese (or one of the well-known names) without asking
/// any service. "长沙市" and "Changsha" both work.
fn known_place(asked: &str) -> Option<Place> {
    let q = asked.trim().trim_end_matches('市').trim();
    if q.is_empty() {
        return None;
    }
    for &(zh, en, cc, lat, lon) in CITIES {
        let name = if q.eq_ignore_ascii_case(zh) {
            zh
        } else if q.eq_ignore_ascii_case(en) {
            en
        } else {
            continue;
        };
        return Some(Place { name: name.into(), country: cc.into(), at: (lat, lon) });
    }
    None
}

/// The best match.
fn parse_place(v: &Value) -> Option<Place> {
    let hit = v.get("results")?.get(0)?;
    let text = |key| hit.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    Some(Place { name: hit.get("name")?.as_str()?.to_string(), country: text("country_code"), at: (hit.get("latitude")?.as_f64()?, hit.get("longitude")?.as_f64()?) })
}

/// "2026-12-07"
fn parse_day(s: &str) -> Option<Day> {
    let mut it = s.split('-');
    let day = Day { year: it.next()?.parse().ok()?, month: it.next()?.parse().ok()?, day: it.next()?.parse().ok()? };
    ((1..=12).contains(&day.month) && (1..=31).contains(&day.day)).then_some(day)
}

fn parse_report(place: Place, v: &Value) -> Option<Report> {
    let now = v.get("current")?;
    let num = |v: &Value, key: &str| v.get(key)?.as_f64().map(|n| n as f32);
    let (sky, words) = describe(now.get("weather_code")?.as_i64()?);
    let daily = v.get("daily")?;
    let col = |key: &str| daily.get(key).and_then(Value::as_array);
    let (dates, codes) = (col("time")?, col("weather_code")?);
    let (highs, lows) = (col("temperature_2m_max")?, col("temperature_2m_min")?);
    let days = (0..dates.len())
        .filter_map(|i| {
            Some(DayAhead {
                day: parse_day(dates[i].as_str()?)?,
                sky: describe(codes.get(i)?.as_i64()?).0,
                high: highs.get(i)?.as_f64()? as f32,
                low: lows.get(i)?.as_f64()? as f32,
            })
        })
        .collect();
    let is_day = now.get("is_day").and_then(Value::as_i64) != Some(0);
    Some(Report { place: place.name, country: place.country, now: num(now, "temperature_2m")?, feels: num(now, "apparent_temperature")?, sky, words, is_day, cached: false, days })
}

#[derive(Serialize, Deserialize)]
struct Cache {
    asked: String,
    name: String,
    country: String,
    lat: f64,
    lon: f64,
    report: Value,
    at: i64,
}

fn cache_file() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.join("data");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(CACHE_FILE))
}

fn save_cache(asked: &str, place: &Place, v: &Value) {
    let Some(path) = cache_file() else { return };
    let c = Cache { asked: asked.into(), name: place.name.clone(), country: place.country.clone(), lat: place.at.0, lon: place.at.1, report: v.clone(), at: chrono::Utc::now().timestamp() };
    if serde_json::to_string(&c).ok().and_then(|s| std::fs::write(path, s).ok()).is_some() {
        log::debug("weather: saved report for offline use");
    } else {
        log::debug("weather: could not save the report");
    }
}

/// The answer kept from the last time the service did answer, for this place.
fn read_cache(asked: &str) -> Option<Report> {
    let c: Cache = serde_json::from_str(&std::fs::read_to_string(cache_file()?).ok()?).ok()?;
    if c.asked != asked {
        return None;
    }
    let age = chrono::Utc::now().timestamp().saturating_sub(c.at);
    if !(0..=CACHE_KEEP_S).contains(&age) {
        return None;
    }
    let place = Place { name: c.name, country: c.country, at: (c.lat, c.lon) };
    let mut r = parse_report(place, &c.report)?;
    r.cached = true;
    Some(r)
}

/// Whatever can be shown when the service is down.
fn saved_or_offline(asked: &str) -> Result<Report, Trouble> {
    match read_cache(asked) {
        Some(r) => {
            log::debug("weather: showing the saved report");
            Ok(r)
        }
        None => Err(Trouble::Offline),
    }
}

fn look_up(asked: &str) -> windows::core::Result<std::result::Result<Report, Trouble>> {
    let net = Net::new()?;
    let place = match known_place(asked) {
        Some(p) => p,
        None => {
            let find = format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language=zh&format=json", url_encode(asked));
            match net.json(&find) {
                Ok(Some(found)) => match parse_place(&found) {
                    Some(p) => p,
                    None => return Ok(Err(Trouble::NoSuchPlace)),
                },
                Ok(None) => {
                    log::debug("weather: place lookup gave no answer");
                    return Ok(saved_or_offline(asked));
                }
                Err(e) => {
                    log::debug(&format!("weather: place lookup failed {:#010x}", e.code().0));
                    return Ok(saved_or_offline(asked));
                }
            }
        }
    };
    let (lat, lon) = place.at;
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.2}&longitude={lon:.2}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days={}",
        DAYS + 1
    );
    match net.json(&url) {
        Ok(Some(v)) => {
            if let Some(mut r) = parse_report(place.clone(), &v) {
                save_cache(asked, &place, &v);
                r.cached = false;
                return Ok(Ok(r));
            }
            log::debug("weather: forecast answer could not be read");
        }
        Ok(None) => log::debug("weather: forecast gave no answer"),
        Err(e) => log::debug(&format!("weather: forecast failed {:#010x}", e.code().0)),
    }
    Ok(saved_or_offline(asked))
}

/// Asks in the background; `AppEvent::Weather` brings the answer.
pub fn fetch(place: String, tx: EventSender) {
    crate::net::spawn("weather", move || {
        let answer = look_up(&place).unwrap_or_else(|e| {
            log::debug(&format!("weather failed: {:#010x}", e.code().0));
            saved_or_offline(&place)
        });
        tx.send(AppEvent::Weather { place, answer });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"current":{"time":"2026-12-06T21:00","temperature_2m":9.0,"apparent_temperature":7.1,"weather_code":3,"is_day":0},
        "daily":{"time":["2026-12-06","2026-12-07"],"weather_code":[3,61],"temperature_2m_max":[9.4,8.9],"temperature_2m_min":[8.7,-7.4]}}"#;

    fn london() -> Place {
        Place { name: "London".into(), country: "GB".into(), at: (51.5, -0.12) }
    }

    #[test]
    fn the_unit_is_the_places_own_unless_chosen() {
        assert!(!fahrenheit(TempUnit::Auto, "IN") && fahrenheit(TempUnit::Auto, "US") && !fahrenheit(TempUnit::Auto, ""));
        assert!(fahrenheit(TempUnit::Fahrenheit, "IN") && !fahrenheit(TempUnit::Celsius, "US"));
        assert_eq!((degrees_unit(19.4, false), degrees_unit(19.4, true)), ("19°C".into(), "67°F".into()));
    }

    #[test]
    fn reads_the_services_answer() {
        let r = parse_report(london(), &serde_json::from_str(ANSWER).unwrap()).unwrap();
        assert_eq!((r.place.as_str(), r.country.as_str()), ("London", "GB"));
        assert_eq!((r.now, r.feels, r.words, r.is_day, r.cached), (9.0, 7.1, "Cloudy", false, false));
        assert_eq!(r.days[1], DayAhead { day: Day { year: 2026, month: 12, day: 7 }, sky: Sky::Rain, high: 8.9, low: -7.4 });
    }

    #[test]
    fn an_answer_without_a_place_or_weather_is_no_answer() {
        assert_eq!(parse_place(&serde_json::json!({ "generationtime_ms": 0.1 })), None);
        assert_eq!(parse_report(london(), &serde_json::json!({ "error": true })), None);
        let hit = serde_json::json!({ "results": [{ "name": "London", "country_code": "GB", "latitude": 51.5, "longitude": -0.12 }] });
        assert_eq!(parse_place(&hit), Some(london()));
    }

    #[test]
    fn chinese_and_english_places_are_known_without_a_service() {
        let a = known_place("长沙").unwrap();
        let b = known_place("Changsha").unwrap();
        let c = known_place("长沙市").unwrap();
        assert_eq!((a.name.as_str(), a.country.as_str()), ("长沙", "CN"));
        assert_eq!((b.name.as_str(), b.country.as_str()), ("Changsha", "CN"));
        assert_eq!(a.at, c.at);
        assert!((a.at.0 - 28.23).abs() < 0.01 && (a.at.1 - 112.94).abs() < 0.01);
        assert_eq!(known_place(" 北京 ").unwrap().country, "CN");
        assert_eq!(known_place("Qqzzxxyyvv"), None);
        assert_eq!(known_place(""), None);
        // The table has no duplicate names and every coordinate is on earth.
        let mut names: Vec<&str> = CITIES.iter().flat_map(|&(zh, en, _, _, _)| [zh, en]).collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count);
        assert!(CITIES.iter().all(|&(_, _, _, lat, lon)| (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)));
    }

    #[test]
    fn a_saved_answer_round_trips() {
        let place = Place { name: "长沙".into(), country: "CN".into(), at: (28.23, 112.94) };
        let v: Value = serde_json::from_str(ANSWER).unwrap();
        let c = Cache { asked: "长沙".into(), name: place.name.clone(), country: place.country.clone(), lat: place.at.0, lon: place.at.1, report: v.clone(), at: chrono::Utc::now().timestamp() };
        let back: Cache = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.asked.as_str(), back.name.as_str(), back.country.as_str()), ("长沙", "长沙", "CN"));
        assert_eq!(back.report, v);
        let r = parse_report(Place { name: back.name, country: back.country, at: (back.lat, back.lon) }, &back.report).unwrap();
        assert_eq!((r.place.as_str(), r.now, r.days.len()), ("长沙", 9.0, 2));
    }

    #[test]
    fn degrees_round_in_either_unit() {
        assert_eq!(degrees(9.4, false), "9°");
        assert_eq!(degrees(-0.4, false), "0°");
        assert_eq!(degrees(0.0, true), "32°");
        assert_eq!(degrees(37.0, true), "99°");
    }

    #[test]
    fn unknown_codes_still_have_a_picture() {
        assert_eq!(describe(95).0, Sky::Storm);
        assert_eq!(describe(1234).0, Sky::Cloudy);
    }

    /// Network check, run by hand: `cargo test weather_for_a_big_city -- --ignored`.
    #[test]
    #[ignore]
    fn weather_for_a_big_city() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let r = look_up("London").unwrap().unwrap();
        assert_eq!((r.place.as_str(), r.country.as_str(), r.days.len()), ("London", "GB", DAYS + 1));
        assert_eq!(look_up("Qqzzxxyyvv").unwrap(), Err(Trouble::NoSuchPlace));
    }
}
