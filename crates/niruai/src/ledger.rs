//! The monthly spend ledger behind the cost cap: one line per paid
//! request (`YYYY-MM<TAB>cost<TAB>model<TAB>task`) in a private file
//! (mode 0600). Requests through an agent program are paid by the user's
//! subscription and are not counted.
use crate::exchange::{Error, ErrorKind};
use std::path::{Path, PathBuf};

pub struct Ledger {
    path: PathBuf,
}

/// The month (UTC) a unix time falls in, `YYYY-MM`.
pub fn month_of(unix_secs: u64) -> String {
    // Civil date from days (Howard Hinnant's algorithm).
    let days = (unix_secs / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}")
}

/// This month (UTC).
pub fn this_month() -> String {
    month_of(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    )
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

impl Ledger {
    /// The ledger in `dir` (`spend.tsv`).
    pub fn open(dir: &Path) -> Ledger {
        Ledger {
            path: dir.join("spend.tsv"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What was spent in `month` (USD).
    pub fn total(&self, month: &str) -> f64 {
        std::fs::read_to_string(&self.path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                (f.next()? == month).then_some(())?;
                f.next()?.trim().parse::<f64>().ok()
            })
            .filter(|c| c.is_finite() && *c >= 0.0)
            .fold(0.0, |a, c| a + c)
    }

    /// Refuse a request whose estimate would take `month` over `cap`, or
    /// any request once the cap is reached. No cap: no limit.
    pub fn check(&self, cap: Option<f64>, estimate: Option<f64>, month: &str) -> Result<(), Error> {
        let Some(cap) = cap else { return Ok(()) };
        let spent = self.total(month);
        if spent >= cap {
            return Err(Error::new(
                ErrorKind::Budget,
                format!("the monthly cap of ${cap:.2} is reached (${spent:.2} spent this month)"),
            ));
        }
        if let Some(e) = estimate {
            if spent + e > cap {
                return Err(Error::new(
                    ErrorKind::Budget,
                    format!(
                        "this request may cost ${e:.3}; with ${spent:.2} spent it would pass the monthly cap of ${cap:.2}"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Count a paid request.
    pub fn record(&self, month: &str, cost: f64, model: &str, task: &str) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if !cost.is_finite() || cost <= 0.0 {
            return Ok(());
        }
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.path)?;
        writeln!(f, "{month}\t{cost:.6}\t{}\t{}", clean(model), clean(task))
    }
}
