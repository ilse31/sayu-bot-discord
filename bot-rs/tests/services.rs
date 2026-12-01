use sayu_bot_rs::ai::{build_messages, RUDY_SYSTEM_PROMPT};
use sayu_bot_rs::weather::{
    format_weather_message, CurrentWeather, ForecastPoint, Location, WeatherReport,
};
use sayu_bot_rs::xbox::data_signature;

#[test]
fn messages_keep_personality_and_chat_history() {
    let history = serde_json::json!([
        {"role":"user","parts":[{"text":"system prompt one"}]},
        {"role":"model","parts":[{"text":"system prompt two"}]},
        {"role":"user","parts":[{"text":"halo"}]},
        {"role":"model","parts":[{"text":"hai juga"}]}
    ]);
    let messages = build_messages("apa kabar", &history);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], RUDY_SYSTEM_PROMPT);
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"], "halo");
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2]["content"], "hai juga");
    assert_eq!(messages[3]["content"], "apa kabar");
}

#[test]
fn weather_message_contains_current_conditions_and_forecast() {
    let report = WeatherReport {
        location: Location {
            name: "Ngawi".into(),
            admin: "Jawa Timur".into(),
            latitude: -7.4,
            longitude: 111.4,
        },
        current: CurrentWeather {
            temp: 31,
            feels_like: 34,
            humidity: 70,
            wind_speed: 8,
            precipitation_probability: 65,
            weather_code: 61,
        },
        pagi: ForecastPoint { temp: 27, code: 2 },
        siang: ForecastPoint { temp: 31, code: 61 },
        sore: ForecastPoint { temp: 29, code: 63 },
        malam: ForecastPoint { temp: 26, code: 3 },
    };
    let message = format_weather_message(&report);
    assert!(message.contains("LAPORAN CUACA NGAWI"));
    assert!(message.contains("31°C"));
    assert!(message.contains("65%"));
    assert!(message.contains("payung"));
}

#[test]
fn xbox_signature_is_order_independent() {
    let items = vec!["halo".to_string(), "forza".to_string()];
    let reversed = vec!["forza".to_string(), "halo".to_string()];
    assert_eq!(data_signature(&items), data_signature(&reversed));
    assert_eq!(data_signature(&items), "forza,halo");
}

#[test]
fn media_parsers_read_api_payloads() {
    use sayu_bot_rs::media::{format_shows, parse_anime_image, parse_dracin, parse_ongoing};
    let image = parse_anime_image(&serde_json::json!({"results":[{"url":"https://x/a.png","artist_name":"A","source_url":""}]})).unwrap();
    assert_eq!(image.url, "https://x/a.png");
    assert_eq!(image.artist.as_deref(), Some("A"));
    assert_eq!(image.source, None);
    assert!(parse_anime_image(&serde_json::json!({"results":[]})).is_none());

    let anime = parse_ongoing(
        &serde_json::json!({"data":{"Page":{"media":[{"title":{"romaji":"Kusuriya","english":null},"averageScore":85,"siteUrl":"https://anilist.co/anime/1","genres":["Drama","Mystery"],"nextAiringEpisode":{"episode":10,"timeUntilAiring":90000}}]}}}),
    );
    assert_eq!(anime[0].title, "Kusuriya");
    assert_eq!(anime[0].score, Some(8.5));
    assert_eq!(anime[0].info, "Drama, Mystery • Ep 10 tayang 1h 1j lagi");

    let dramas = parse_dracin(
        &serde_json::json!({"results":[{"id":7,"name":"Love Between Fairy and Devil","original_name":"苍兰诀","vote_average":8.2,"first_air_date":"2022-08-07","poster_path":"/p.jpg"},{"name":"no id"}]}),
    );
    assert_eq!(dramas.len(), 1);
    assert_eq!(dramas[0].title, "Love Between Fairy and Devil (苍兰诀)");
    assert_eq!(
        dramas[0].image.as_deref(),
        Some("https://image.tmdb.org/t/p/w500/p.jpg")
    );
    assert!(format_shows(&dramas).starts_with("**1. [Love Between Fairy and Devil (苍兰诀)](https://www.themoviedb.org/tv/7)**\n⭐ 8.2 • Tayang 2022"));
}
