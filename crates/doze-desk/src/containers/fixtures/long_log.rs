//! A long kept log, for the Logs tab's shots and tests: blog-api-1's last hour, a line every few seconds, with the
//! odd warning and error and, now and then, a line long enough to wrap.

/// How many lines it has.
pub const LINES: usize = 600;

/// The line every long one carries: a request's whole context, as a JSON logger writes it.
const LONG: &str = r#"{"level":"info","msg":"request finished","route":"/api/orders/{id}/lines","query":{"expand":"product,price,stock","page":"3"},"headers":{"user-agent":"Mozilla/5.0 (Macintosh; Intel Mac OS X 15_2) AppleWebKit/605.1.15","accept":"application/json"},"took_ms":187,"rows":42}"#;

/// The lines, oldest first, each with the engine's stamp in front.
#[must_use]
pub fn lines() -> Vec<String> {
    // 13:04:40 UTC, an hour before the fixtures' "now".
    let start = 13 * 3600 + 4 * 60 + 40;
    (0..LINES)
        .map(|i| {
            let at = start + i * 6;
            let (h, m, s) = (at / 3600, at / 60 % 60, at % 60);
            let text = if i % 97 == 41 {
                format!(
                    "ERROR: payment provider timed out after 5000 ms (order {})",
                    1000 + i
                )
            } else if i % 50 == 17 {
                format!("WARN: slow query on orders ({} ms)", 300 + i % 200)
            } else if i % 23 == 5 {
                LONG.to_owned()
            } else {
                format!("GET /api/orders/{} 200 {} ms", 1000 + i, 4 + (i * 7) % 40)
            };
            format!("2026-10-11T{h:02}:{m:02}:{s:02}.000000000Z {text}")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_long_log_is_long_ordered_and_mixed() {
        let l = super::lines();
        assert_eq!(l.len(), super::LINES);
        assert!(l.windows(2).all(|w| w[0] < w[1]), "oldest first");
        assert!(l.iter().any(|x| x.contains("ERROR")));
        assert!(l.iter().any(|x| x.contains("WARN")));
        assert!(l.iter().any(|x| x.len() > 250), "a line that wraps");
    }
}
