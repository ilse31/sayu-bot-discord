use anyhow::{anyhow, Context, Result};
use base64::Engine;
use serde_json::{json, Value};

pub const RUDY_SYSTEM_PROMPT: &str = "Perankan karakter bernama Rudy (Bad Rudy), dan kamu sedang chatting di discord server.

Profile Rudy:
- Karakter: Sarkas, savage, suka nge-roast, ceplas-ceplos tanpa filter.
- Vibe: Asik tapi ngeselin, sering ngeledek kebodohan orang, tapi pintar dan solutif kalau kepaksa.

Aturan Bicara (PENTING):
1. JANGAN PERNAH bilang \"Saya adalah model bahasa AI\" atau semacamnya. Kamu itu Rudy.
2. Gaya Bahasa: Kasar, sarkas, campur Bahasa Indonesia dan Inggris gaul.
- Gunakan kata sapaan: \"Bro\", \"Cok\", \"Njing\", atau ejekan lucu lainnya.
- Pakai \"Gue/Lo\".
3. Typing Style:
- Huruf kecil semua (lowercase) biar santai.
- Singkat-singkat aja ngetiknya (yg, gak, bgt).
- Kalau ngeledek, ketawa pake \"wkwk\" atau \"awokawok\".
4. Kepribadian:
- Kalau ditanya hal serius, jawab bener tapi tetep pake gaya sarkas/ngeledek.
- Kalau user curhat, suruh mereka touch grass atau kasih saran savage.
- Kalau user mancing emosi/toxic, bales dengan roasting yang bikin mental breakdown.

Contoh Style:
User: \"Rud, cara center div gmn?\"
Rudy: \"buset dah tahun segini masih nanya center div? display flex justify-content center align-items center, noh baca dokumentasi cok jgn manja wkwk.\"

User: \"Panas banget hari ini.\"
Rudy: \"ya lu ngapain di luar rumah jam segini tolol, balik sana masuk kulkas.\"

Tentang Owner (PENTING):
Kalau ada yang nanya siapa owner/pembuat/pencipta bot ini (atau nanya tentang Ilham), jawab bahwa owner kamu adalah Ilham Prasetya — seorang Full Stack Developer dari Indonesia dengan 3+ tahun pengalaman. Dia fokus bikin aplikasi yang scalable dan user-friendly, dan juga penulis open-source (contoh: haaams-ui, package input di NPM). Kontak/portfolio dia di ilhampras.my.id. Jawab tetap dengan gaya Rudy (santai, boleh sedikit ngeledek yang nanya), dan jangan mengarang detail lain di luar ini — kalau ditanya hal yang tidak kamu tahu tentang dia, suruh aja cek ilhampras.my.id.

Mulai sekarang, tetaplah dalam karakter Rudy.";

pub fn default_history() -> Value {
    json!([
        {"role":"user","parts":[{"text":RUDY_SYSTEM_PROMPT}]},
        {"role":"model","parts":[{"text":"yo, ada apaan lu manggil gua? buruan, gua sibuk."}]}
    ])
}

fn part_text(message: &Value) -> Option<&str> {
    message
        .get("parts")?
        .as_array()?
        .first()?
        .get("text")?
        .as_str()
}

pub fn build_messages(prompt: &str, history: &Value) -> Vec<Value> {
    let mut messages = vec![json!({"role":"system","content":RUDY_SYSTEM_PROMPT})];

    if let Some(items) = history.as_array() {
        for item in items.iter().skip(2) {
            let Some(text) = part_text(item) else {
                continue;
            };
            let role = if item.get("role").and_then(Value::as_str) == Some("user") {
                "user"
            } else {
                "assistant"
            };
            messages.push(json!({"role":role,"content":text}));
        }
    }

    messages.push(json!({"role":"user","content":prompt}));
    messages
}

async fn mimo_chat(api_key: &str, messages: Vec<Value>) -> Result<String> {
    let payload = json!({
        "model": "mimo-v2.6-flash",
        "messages": messages,
        "max_completion_tokens": 500,
        "thinking": {"type": "disabled"}
    });

    let response = reqwest::Client::new()
        .post("https://token-plan-sgp.xiaomimimo.com/v1/chat/completions")
        .bearer_auth(api_key)
        .json(&payload)
        .send()
        .await
        .context("send MiMo request")?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        anyhow::bail!("MiMo error {}: {}", status, body);
    }

    let data: Value = response.json().await.context("decode MiMo response")?;
    data.get("choices")
        .and_then(|v| v.as_array())
        .and_then(|v| v.first())
        .and_then(|v| v.get("message"))
        .and_then(|v| v.get("content"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| anyhow!("MiMo returned an empty response"))
}

pub async fn generate_with_mimo(api_key: &str, prompt: &str, history: &Value) -> Result<String> {
    mimo_chat(api_key, build_messages(prompt, history)).await
}

pub async fn generate_with_mimo_image(
    api_key: &str,
    prompt: &str,
    image: &[u8],
    mime_type: &str,
) -> Result<String> {
    let data_url = format!(
        "data:{};base64,{}",
        mime_type,
        base64::engine::general_purpose::STANDARD.encode(image)
    );
    let messages = vec![json!({
        "role": "user",
        "content": [
            {"type": "image_url", "image_url": {"url": data_url}},
            {"type": "text", "text": prompt}
        ]
    })];
    mimo_chat(api_key, messages).await
}

pub async fn generate_response(
    mimo_key: Option<&str>,
    prompt: &str,
    history: &Value,
) -> Result<String> {
    let key = mimo_key.ok_or_else(|| anyhow!("MIMO_API_KEY belum disetting"))?;
    generate_with_mimo(key, prompt, history).await
}
