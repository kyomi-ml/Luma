use super::*;

// Keep detailed results aligned with the bounded local journal. Regular home
// refreshes request totals only and never pay for the per-event grouping.
const EVENT_LIMIT: i64 = 12_000;

fn bounds(period: &Value) -> Result<(i64, i64)> {
    let from = period["from"].as_i64().ok_or("period start")?;
    let to = period["to"].as_i64().ok_or("period end")?;
    if from < 0 || from >= to || to > 9_007_199_254_740_991 {
        return Err("invalid period".into());
    }
    Ok((from, to))
}

fn total(c: &Connection, from: i64, to: i64) -> Result<Value> {
    let (played, first): (i64, Option<i64>) = c.query_row(
        "SELECT COALESCE(SUM(MIN(started_ms+played_ms,?2)-MAX(started_ms,?1)),0), MIN(started_ms)
        FROM listen_intervals WHERE started_ms<?2 AND started_ms+played_ms>?1 AND played_ms>0",
        params![from, to],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(json!({"ms":played,"since":first}))
}

pub(super) fn summary(c: &Connection, request: &Value, epoch: u64) -> Result<Value> {
    let details = request["events"] == true;
    if (details || !request["epoch"].is_null()) && request["epoch"].as_u64() != Some(epoch) {
        return Err("obsolete Replay request".into());
    }
    let (from, to) = bounds(request)?;
    let mut result = total(c, from, to)?;
    if !details {
        return Ok(result);
    }
    if !request["previous"].is_null() {
        let (start, end) = bounds(&request["previous"])?;
        if end > from {
            return Err("overlapping Replay periods".into());
        }
        result["previous"] = total(c, start, end)?;
    }
    // Clip each *interval*, not the whole launch. Pauses, seeks, multiple
    // intervals and playback crossing midnight must not inflate the result.
    let mut query = c.prepare(
        "SELECT e.id,e.started_ms,SUM(MIN(i.started_ms+i.played_ms,?2)-MAX(i.started_ms,?1))
        FROM listen_intervals i JOIN play_events e ON i.event_id=e.id
        WHERE i.started_ms<?2 AND i.started_ms+i.played_ms>?1 AND i.played_ms>0
        AND length(e.id) BETWEEN 1 AND 64 AND e.id NOT GLOB '*[^a-zA-Z0-9_-]*'
        GROUP BY e.id ORDER BY e.started_ms DESC,e.id LIMIT ?3",
    )?;
    let mut rows = query.query(params![from, to, EVENT_LIMIT + 1])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        if events.len() == EVENT_LIMIT as usize {
            result["limited"] = json!(true);
            break;
        }
        let id: String = row.get(0)?;
        let at: i64 = row.get(1)?;
        let ms: i64 = row.get(2)?;
        events.push(json!({"id":id,"at":at,"ms":ms}));
    }
    result["events"] = Value::Array(events);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_stats_cuts_on_interval_edges_and_keeps_names_out_of_ipc() -> Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch(SCHEMA)?;
        c.execute_batch(
            "INSERT INTO play_events(id,track_key,source,started_ms) VALUES
            ('a','private-track','private-source',200),
            ('b','second','device',1000);
            INSERT INTO listen_intervals(id,event_id,started_ms,played_ms) VALUES
            ('1','a',200,300), ('2','a',900,250), ('3','b',1000,900), ('4','b',1900,10);",
        )?;
        let plain = summary(&c, &json!({"from":1000,"to":1900}), 7)?;
        assert_eq!(plain, json!({"ms":1050,"since":900}));
        let query =
            json!({"from":1000,"to":1900,"events":true,"epoch":7,"previous":{"from":0,"to":1000}});
        let data = summary(&c, &query, 7)?;
        assert_eq!(data["ms"], 1050);
        assert_eq!(data["previous"]["ms"], 400);
        assert_eq!(
            data["events"],
            json!([
                {"id":"b","at":1000,"ms":900},{"id":"a","at":200,"ms":150}
            ])
        );
        assert!(!data.to_string().contains("private"));
        assert!(summary(&c, &query, 8).is_err());
        assert!(summary(&c, &json!({"from":0,"to":500,"events":true}), 7).is_err());
        assert!(summary(&c, &json!({"from":500,"to":500}), 7).is_err());
        assert!(summary(&c, &json!({"from":-1,"to":10}), 7).is_err());
        let empty = summary(
            &c,
            &json!({"from":2000,"to":3000,"events":true,"epoch":7}),
            7,
        )?;
        assert_eq!(empty["ms"], 0);
        assert!(empty["since"].is_null());
        assert_eq!(empty["events"], json!([]));
        Ok(())
    }
}
