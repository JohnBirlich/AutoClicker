use std::time::Duration;

const NANOS_PER_SECOND: u64 = 1_000_000_000;
const NANOS_PER_SECOND_DECIMAL: &str = "1000000000";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedRate {
    requested_cps: String,
    interval: Duration,
}

impl FixedRate {
    pub fn requested_cps(&self) -> &str {
        &self.requested_cps
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpeedMode {
    Maximum,
    FixedCps(FixedRate),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RateParseError {
    Empty,
    NotANumber,
    Zero,
}

impl std::fmt::Display for RateParseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => formatter.write_str("Введите частоту кликов."),
            Self::NotANumber => formatter.write_str("Введите положительное целое число."),
            Self::Zero => formatter.write_str("Частота должна быть больше нуля."),
        }
    }
}

impl std::error::Error for RateParseError {}

/// Accepts any positive decimal integer. There is no configurable CPS ceiling.
/// Values above nanosecond timer precision are treated as unthrottled maximum speed.
pub fn parse_cps(input: &str) -> Result<FixedRate, RateParseError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(RateParseError::Empty);
    }
    if !input.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(RateParseError::NotANumber);
    }

    let normalized = input.trim_start_matches('0');
    if normalized.is_empty() {
        return Err(RateParseError::Zero);
    }

    let interval = interval_for_decimal(normalized);
    Ok(FixedRate {
        requested_cps: normalized.to_owned(),
        interval,
    })
}

fn interval_for_decimal(cps: &str) -> Duration {
    if cps.len() > NANOS_PER_SECOND_DECIMAL.len()
        || (cps.len() == NANOS_PER_SECOND_DECIMAL.len() && cps > NANOS_PER_SECOND_DECIMAL)
    {
        return Duration::ZERO;
    }

    let cps = cps
        .parse::<u64>()
        .expect("validated decimal CPS value must fit in u64");
    Duration::from_nanos(NANOS_PER_SECOND / cps)
}

/// Groups decimal digits in threes for the statistics display, for example
/// `format_count(1_234_567)` returns `"1 234 567"`.
pub fn format_count(value: u64) -> String {
    let digits = value.to_string();
    // All digits are ASCII, so byte slicing stays on char boundaries.
    // Groups of three from the right: the first group may be shorter.
    let lead = digits.len() % 3;
    let mut groups: Vec<&str> = Vec::with_capacity(digits.len() / 3 + 1);
    if lead > 0 {
        groups.push(&digits[..lead]);
    }
    for chunk in digits[lead..].as_bytes().chunks(3) {
        // Safe conversion: the chunks come from an ASCII decimal string.
        groups.push(std::str::from_utf8(chunk).expect("ASCII decimal chunk"));
    }
    groups.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_counts_with_thousands_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(7), "7");
        assert_eq!(format_count(100), "100");
        assert_eq!(format_count(1_000), "1 000");
        assert_eq!(format_count(12_345), "12 345");
        assert_eq!(format_count(1_234_567), "1 234 567");
        assert_eq!(format_count(u64::MAX), "18 446 744 073 709 551 615");
    }

    #[test]
    fn parses_positive_rates_and_normalizes_leading_zeroes() {
        let rate = parse_cps("1").unwrap();
        assert_eq!(rate.requested_cps(), "1");
        assert_eq!(rate.interval(), Duration::from_secs(1));

        let rate = parse_cps(" 000250 ").unwrap();
        assert_eq!(rate.requested_cps(), "250");
        assert_eq!(rate.interval(), Duration::from_millis(4));
    }

    #[test]
    fn has_no_arbitrary_cps_ceiling() {
        let rate = parse_cps("100001").unwrap();
        assert_eq!(rate.requested_cps(), "100001");
        assert_eq!(rate.interval(), Duration::from_nanos(9_999));

        let rate = parse_cps("1000000000").unwrap();
        assert_eq!(rate.interval(), Duration::from_nanos(1));

        let rate = parse_cps("999999999999999999999999999999999999999999999999").unwrap();
        assert_eq!(rate.interval(), Duration::ZERO);
    }

    #[test]
    fn rejects_empty_non_numeric_and_zero_rates() {
        assert_eq!(parse_cps("  "), Err(RateParseError::Empty));
        assert_eq!(parse_cps("fast"), Err(RateParseError::NotANumber));
        assert_eq!(parse_cps("0"), Err(RateParseError::Zero));
        assert_eq!(parse_cps("0000"), Err(RateParseError::Zero));
        assert_eq!(parse_cps("-20"), Err(RateParseError::NotANumber));
    }
}
