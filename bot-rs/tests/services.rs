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
