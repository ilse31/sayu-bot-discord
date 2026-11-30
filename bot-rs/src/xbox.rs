use anyhow::{Context, Result};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct XboxGame {
    pub id: String,
    pub title: String,
    pub image: String,
    pub url: String,
    pub original_price: Option<String>,
    pub sale_price: Option<String>,
    pub discount: i64,
    pub description: Option<String>,
    pub leaving_date: Option<String>,
}

pub fn data_signature(items: &[String]) -> String {
    let mut items = items.to_vec();
    items.sort();
    items.join(",")
}

fn reco_item(item: &Value) -> XboxGame {
    let id = item
        .get("ID")
        .or_else(|| item.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let title = item
        .get("Title")
        .or_else(|| item.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();
    let price = item
        .get("PurchaseOptions")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
        .cloned()
        .unwrap_or(Value::Null);
    let original_price = price
        .get("ListPrice")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let sale_price = price
        .get("Price")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let parse_price = |value: &Option<String>| {
        value
            .as_deref()
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.')
            .collect::<String>()
            .parse::<f64>()
            .unwrap_or_default()
    };
    let original = parse_price(&original_price);
    let sale = parse_price(&sale_price);
    let discount = if original > 0.0 {
        ((original - sale) / original * 100.0).round() as i64
    } else {
        0
    };

    XboxGame {
        id: id.clone(),
        title,
        image: item
            .get("ImageBoxArt")
            .or_else(|| item.get("image"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        url: format!("https://www.xbox.com/games/store/{}", id),
        original_price,
        sale_price,
        discount,
        description: item
            .get("Description")
            .or_else(|| item.get("description"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        leaving_date: None,
    }
}

async fn fetch_reco(list_path: &str) -> Result<Vec<XboxGame>> {
    let url = format!(
        "https://reco-public.rec.mp.microsoft.com/channels/Reco/V8.0/Lists/api/list/{}",
        list_path
    );
    let data: Value = reqwest::Client::new()
        .get(url)
        .query(&[
            ("market", "id"),
            ("language", "id-id"),
            ("itemType", "Game"),
            ("deviceFamily", "Windows.Xbox"),
            ("count", "20"),
            ("skipItems", "0"),
        ])
        .send()
        .await
        .context("send Xbox reco request")?
        .error_for_status()
        .context("Xbox reco API error")?
        .json()
        .await
        .context("decode Xbox reco response")?;

    let items = data
        .get("Items")
        .or_else(|| data.get("items"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(items.iter().take(10).map(reco_item).collect())
}

pub async fn fetch_deals() -> Result<Vec<XboxGame>> {
    fetch_reco("Computed/Deal").await
}

pub async fn fetch_free_games() -> Result<Vec<XboxGame>> {
    fetch_reco("collection/FreePlayDays").await
}

pub async fn fetch_gamepass() -> Result<(Vec<XboxGame>, Vec<XboxGame>)> {
    let data: Value = reqwest::Client::new()
        .get("https://catalog.gamepass.com/products/api/v1.1/games")
        .query(&[("market", "id"), ("language", "id-id")])
        .send()
        .await
        .context("send Game Pass request")?
        .error_for_status()
        .context("Game Pass API error")?
        .json()
        .await
        .context("decode Game Pass response")?;

    let games = data
        .get("products")
        .or_else(|| data.get("games"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut new_games = Vec::new();
    let mut leaving = Vec::new();

    for game in games {
        let id = game
            .get("id")
            .or_else(|| game.get("productId"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if id.is_empty() {
            continue;
        }
        let item = XboxGame {
            id: id.clone(),
            title: game
                .get("title")
                .or_else(|| game.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_string(),
            image: game
                .get("imageTile")
                .or_else(|| game.get("image"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            url: format!("https://www.xbox.com/games/store/{}", id),
            original_price: None,
            sale_price: None,
            discount: 0,
            description: None,
            leaving_date: game
                .get("leavingDate")
                .or_else(|| game.get("leaving_date"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        };
        if item.leaving_date.is_some() && leaving.len() < 5 {
            leaving.push(item.clone());
        }
        let added = game
            .get("dateAdded")
            .or_else(|| game.get("date_added"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !added.is_empty() && new_games.len() < 10 {
            new_games.push(item);
        }
    }

    Ok((new_games, leaving))
}

pub fn format_deals(games: &[XboxGame]) -> String {
    if games.is_empty() {
        return "Tidak ada deals yang tersedia saat ini.".to_string();
    }
    games
        .iter()
        .enumerate()
        .map(|(index, game)| {
            let discount = if game.discount > 0 {
                format!(" **-{}%**", game.discount)
            } else {
                String::new()
            };
            format!(
                "{}. **[{}]({})**{}\n   ~~{}~~ → **{}**",
                index + 1,
                game.title,
                game.url,
                discount,
                game.original_price.as_deref().unwrap_or("N/A"),
                game.sale_price.as_deref().unwrap_or("N/A")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_free(games: &[XboxGame]) -> String {
    if games.is_empty() {
        return "Tidak ada free games saat ini.".to_string();
    }
    games
        .iter()
        .enumerate()
        .map(|(index, game)| format!("{}. **[{}]({})**", index + 1, game.title, game.url))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_gamepass(new_games: &[XboxGame], leaving: &[XboxGame]) -> String {
    let mut parts = Vec::new();
    if !new_games.is_empty() {
        parts.push(format!(
            "**🆕 Baru Masuk**\n{}",
            new_games
                .iter()
                .enumerate()
                .map(|(index, game)| format!("{}. **{}**", index + 1, game.title))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    if !leaving.is_empty() {
        parts.push(format!(
            "**⚠️ Segera Keluar**\n{}",
            leaving
                .iter()
                .enumerate()
                .map(|(index, game)| format!(
                    "{}. **{}** ({})",
                    index + 1,
                    game.title,
                    game.leaving_date.as_deref().unwrap_or("segera")
                ))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    if parts.is_empty() {
        "Tidak ada update Game Pass saat ini.".to_string()
    } else {
        parts.join("\n\n")
    }
}
