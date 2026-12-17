//! Outbound only. Credentials expire when the application closes.
use crate::queue::TaskInfo;
use std::sync::Mutex;
#[derive(Clone, serde::Deserialize)]
pub struct Bot {
    token: String,
    chat: String,
    events: Vec<String>,
}
static BOT: Mutex<Option<Bot>> = Mutex::new(None);
static LAST_ERROR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn send(bot: &Bot, text: &str) -> Result<(), String> {
    let (a, b) = bot.token.split_once(':').ok_or("Token format")?;
    if a.is_empty()
        || !a.bytes().all(|c| c.is_ascii_digit())
        || b.len() < 16
        || !super::valid(b.replace('-', "_").as_str())
        || bot.chat.parse::<i64>().is_err()
    {
        return Err("Token / chat ID".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(std::time::Duration::from_secs(12)))
        .build()
        .into();
    let ok = agent
        .post(format!(
            "https://api.telegram.org/bot{}/sendMessage",
            bot.token
        ))
        .send_json(serde_json::json!({"chat_id":bot.chat,"text":text}))
        .and_then(|mut response| response.body_mut().read_json::<serde_json::Value>())
        .is_ok_and(|v| v["ok"] == true);
    if ok {
        Ok(())
    } else {
        Err("Telegram delivery failed".into())
    }
}
#[tauri::command]
pub async fn configure_bot(bot: Option<Bot>) -> Result<(), String> {
    if let Some(test) = bot.clone() {
        tokio::task::spawn_blocking(move || send(&test, "Telegram Combine · Test / Проверка"))
            .await
            .map_err(|_| "Delivery error")??;
    }
    let daily = bot
        .as_ref()
        .is_some_and(|b| b.events.iter().any(|e| e == "Daily"));
    *BOT.lock().unwrap() = bot;
    schedule(daily);
    LAST_ERROR.store(false, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}
#[tauri::command]
pub fn bot_state() -> (bool, bool) {
    (
        BOT.lock().unwrap().is_some(),
        LAST_ERROR.load(std::sync::atomic::Ordering::Relaxed),
    )
}
pub fn event(task: &TaskInfo) {
    let status = format!("{:?}", task.status);
    let Some(bot) = BOT
        .lock()
        .unwrap()
        .clone()
        .filter(|b| b.events.contains(&status))
    else {
        return;
    };
    let msg = format!(
        "Telegram Combine · {} · {}\n{} / {} · ⚠ {} · {} s",
        task.kind,
        status,
        task.run.processed,
        task.run.total,
        task.run.errors,
        (task.run.ended - task.run.started.max(task.run.created)) / 1000
    );
    tokio::task::spawn_blocking(move || {
        if send(&bot, &msg).is_err() {
            LAST_ERROR.store(true, std::sync::atomic::Ordering::Relaxed)
        }
    });
}

static DIGEST: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::new(None);
fn schedule(enabled: bool) {
    let mut timer = DIGEST.lock().unwrap();
    if let Some(task) = timer.take() {
        task.abort()
    }
    if enabled {
        *timer = Some(tokio::spawn(async {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(86400)).await;
                let Some(bot) = BOT.lock().unwrap().clone() else {
                    break;
                };
                let result=tokio::task::spawn_blocking(move||{
                    let db=super::database().map_err(|_|"Statistics unavailable")?;
                    let since=chrono::Utc::now().timestamp_millis()-86_400_000;
                    let (total,failed):(i64,i64)=db.query_row("SELECT count(*),count(*) FILTER(WHERE json_extract(body,'$.status') IN ('Failed','Partial')) FROM stats WHERE json_extract(body,'$.run.ended')>=?",[since],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|"Daily report")?;
                    send(&bot,&format!("Telegram Combine · 24 h\nВсего / Total · {total}\nОшибки / Failed + partial · {failed}"))
                }).await;
                if !matches!(result, Ok(Ok(()))) {
                    LAST_ERROR.store(true, std::sync::atomic::Ordering::Relaxed)
                }
            }
        }));
    }
}
