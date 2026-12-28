use chrono::TimeDelta;

pub fn repo_name(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

pub fn duration(delta: TimeDelta) -> String {
    let seconds = delta.num_seconds().max(0);
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds}s"),
        (0, minutes, seconds) => format!("{minutes}m {seconds:02}s"),
        (hours, minutes, _) => format!("{hours}h {minutes:02}m"),
    }
}

pub fn age(delta: TimeDelta) -> String {
    match delta.num_minutes() {
        ..1 => "now".into(),
        minutes @ 1..60 => format!("{minutes}m ago"),
        minutes @ 60..1440 => format!("{}h ago", minutes / 60),
        minutes => format!("{}d ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_ages_use_the_largest_units() {
        assert_eq!(duration(TimeDelta::seconds(9)), "9s");
        assert_eq!(duration(TimeDelta::seconds(245)), "4m 05s");
        assert_eq!(duration(TimeDelta::seconds(3780)), "1h 03m");
        assert_eq!(age(TimeDelta::seconds(20)), "now");
        assert_eq!(age(TimeDelta::minutes(125)), "2h ago");
        assert_eq!(age(TimeDelta::days(4)), "4d ago");
    }
}
