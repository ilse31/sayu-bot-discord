use anyhow::{anyhow, Context, Result};
use serde_json::Value;

use crate::text::weather_info;

#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub name: String,
    pub admin: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CurrentWeather {
    pub temp: i64,
    pub feels_like: i64,
    pub humidity: i64,
    pub wind_speed: i64,
    pub precipitation_probability: i64,
    pub weather_code: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForecastPoint {
    pub temp: i64,
    pub code: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherReport {
    pub location: Location,
    pub current: CurrentWeather,
    pub pagi: ForecastPoint,
    pub siang: ForecastPoint,
    pub sore: ForecastPoint,
    pub malam: ForecastPoint,
}

fn round_f64(value: &Value) -> i64 {
    value.as_f64().unwrap_or_default().round() as i64
}

pub async fn get_coordinates(city: &str) -> Result<Option<Location>> {
    let data: Value = reqwest::Client::new()
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[
            ("name", city),
            ("count", "1"),
            ("language", "id"),
            ("format", "json"),
        ])
        .send()
        .await
        .context("send Open-Meteo geocoding request")?
        .json()
        .await
        .context("decode Open-Meteo geocoding response")?;

    let Some(result) = data
        .get("results")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
    else {
        return Ok(None);
    };

    Ok(Some(Location {
        name: result
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(city)
            .to_string(),
        admin: result
            .get("admin1")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        latitude: result
            .get("latitude")
            .and_then(Value::as_f64)
            .unwrap_or_default(),
        longitude: result
            .get("longitude")
            .and_then(Value::as_f64)
            .unwrap_or_default(),
    }))
}

pub async fn get_weather(city: &str) -> Result<Option<WeatherReport>> {
    let Some(location) = get_coordinates(city).await? else {
        return Ok(None);
    };

    let data: Value = reqwest::Client::new()
        .get("https://api.open-meteo.com/v1/forecast")
        .query(&[
            ("latitude", location.latitude.to_string()),
            ("longitude", location.longitude.to_string()),
            ("current", "temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m,precipitation_probability".to_string()),
            ("hourly", "temperature_2m,weather_code".to_string()),
            ("timezone", "Asia/Jakarta".to_string()),
            ("forecast_days", "1".to_string()),
        ])
        .send()
        .await
        .context("send Open-Meteo weather request")?
        .json()
        .await
        .context("decode Open-Meteo weather response")?;

    let current = data
        .get("current")
        .ok_or_else(|| anyhow!("Open-Meteo response missing current weather"))?;
    let hourly = data
        .get("hourly")
        .ok_or_else(|| anyhow!("Open-Meteo response missing hourly weather"))?;
    let times = hourly
        .get("time")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let temps = hourly
        .get("temperature_2m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let codes = hourly
        .get("weather_code")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut points = [
        (6, ForecastPoint { temp: 0, code: 0 }),
        (12, ForecastPoint { temp: 0, code: 0 }),
        (17, ForecastPoint { temp: 0, code: 0 }),
        (21, ForecastPoint { temp: 0, code: 0 }),
    ];

    for (index, time) in times.iter().enumerate() {
        let Some(time) = time.as_str() else { continue };
        let Ok(hour) = time.get(11..13).unwrap_or_default().parse::<i64>() else {
            continue;
        };
        if let Some((_, point)) = points.iter_mut().find(|(wanted, _)| *wanted == hour) {
            point.temp = temps.get(index).map(round_f64).unwrap_or_default();
            point.code = codes.get(index).and_then(Value::as_i64).unwrap_or_default();
        }
    }

    Ok(Some(WeatherReport {
        location,
        current: CurrentWeather {
            temp: current
                .get("temperature_2m")
                .map(round_f64)
                .unwrap_or_default(),
            feels_like: current
                .get("apparent_temperature")
                .map(round_f64)
                .unwrap_or_default(),
            humidity: current
                .get("relative_humidity_2m")
                .map(round_f64)
                .unwrap_or_default(),
            wind_speed: current
                .get("wind_speed_10m")
                .map(round_f64)
                .unwrap_or_default(),
            precipitation_probability: current
                .get("precipitation_probability")
                .map(round_f64)
                .unwrap_or_default(),
            weather_code: current
                .get("weather_code")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
        },
        pagi: points[0].1.clone(),
        siang: points[1].1.clone(),
        sore: points[2].1.clone(),
        malam: points[3].1.clone(),
    }))
}

fn weather_tip(report: &WeatherReport) -> &'static str {
    if report.current.precipitation_probability > 50 {
        "Jangan lupa bawa payung! ☔"
    } else if report.current.temp > 32 {
        "Cuaca panas, minum air yang banyak ya! 💧"
    } else if report.current.temp < 20 {
        "Agak dingin nih, pake jaket! 🧥"
    } else if report.current.humidity > 80 {
        "Kelembapan tinggi, hati-hati gerah! 💦"
    } else if report.current.wind_speed > 30 {
        "Angin kencang, hati-hati di jalan! 🌬️"
    } else {
        "Cuaca bagus untuk beraktivitas! 😊"
    }
}

pub fn format_weather_message(report: &WeatherReport) -> String {
    let now = chrono::Local::now();
    let weekdays = [
        "Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu",
    ];
    let months = [
        "",
        "Januari",
        "Februari",
        "Maret",
        "April",
        "Mei",
        "Juni",
        "Juli",
        "Agustus",
        "September",
        "Oktober",
        "November",
        "Desember",
    ];
    let weekday = weekdays[now.format("%w").to_string().parse::<usize>().unwrap_or(0)];
    let month = months[now.format("%m").to_string().parse::<usize>().unwrap_or(1)];
    let date = format!(
        "{}, {} {} {}",
        weekday,
        now.format("%d"),
        month,
        now.format("%Y")
    );
    let hour = now.format("%H").to_string().parse::<i64>().unwrap_or(0);
    let greeting = if hour < 12 {
        "Selamat pagi"
    } else if hour < 15 {
        "Selamat siang"
    } else if hour < 18 {
        "Selamat sore"
    } else {
        "Selamat malam"
    };
    let current_info = weather_info(report.current.weather_code);
    let location_name = if report.location.admin.is_empty() {
        report.location.name.clone()
    } else {
        format!("{}, {}", report.location.name, report.location.admin)
    };

    let forecast_line = |label: &str, point: &ForecastPoint| {
        let info = weather_info(point.code);
        format!(
            "• {}: {} {} ({}°C)",
            label, info.emoji, info.description, point.temp
        )
    };

    format!(
        "{} **LAPORAN CUACA {}** - {}\n\n{} warga {}!\n\n🌡️ **Suhu:** {}°C (terasa {}°C)\n💧 **Kelembapan:** {}%\n💨 **Angin:** {} km/jam\n🌧️ **Peluang Hujan:** {}%\n☁️ **Kondisi:** {}\n\n📅 **PRAKIRAAN HARI INI:**\n{}\n{}\n{}\n{}\n\n💡 **Tips:** {}\n\n_Sekian laporan cuaca hari ini. Tetap semangat!_ ⛅",
        current_info.emoji,
        report.location.name.to_uppercase(),
        date,
        greeting,
        location_name,
        report.current.temp,
        report.current.feels_like,
        report.current.humidity,
        report.current.wind_speed,
        report.current.precipitation_probability,
        current_info.description,
        forecast_line("Pagi", &report.pagi),
        forecast_line("Siang", &report.siang),
        forecast_line("Sore", &report.sore),
        forecast_line("Malam", &report.malam),
        weather_tip(report),
    )
}
