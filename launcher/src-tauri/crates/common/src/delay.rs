//! A wait of some milliseconds, with JavaScript's timer rules.

/// `await delay(ms)`: a `setTimeout` of `ms` milliseconds. A timeout below 1 ms (also a negative
/// or NaN one) is 1 ms, as Node's timers make it.
pub async fn delay(ms: f64) {
    tokio::time::sleep(crate::js::timeout_duration(ms)).await;
}

#[cfg(test)]
mod tests {
    #[tokio::test(start_paused = true)]
    async fn waits_the_milliseconds() {
        let start = tokio::time::Instant::now();
        super::delay(250.0).await;
        assert_eq!(start.elapsed().as_millis(), 250);
        let start = tokio::time::Instant::now();
        super::delay(0.0).await;
        assert_eq!(start.elapsed().as_millis(), 1);
    }
}
