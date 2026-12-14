use std::process::Command;
use std::time::Duration;

use amane::Service;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RailClock {
    pub day_month: String,
    pub long_date: String,
    pub time: String,
}

impl RailClock {
    pub fn snapshot() -> Self {
        Self::read().clone()
    }
}

impl Service for RailClock {
    fn new() -> Self {
        read_clock()
    }

    fn interval() -> Duration {
        Duration::from_secs(1)
    }

    fn update(&mut self) -> bool {
        let next = read_clock();
        if *self == next {
            return false;
        }

        *self = next;
        true
    }
}

fn read_clock() -> RailClock {
    const MONTHS: [&str; 12] = [
        "JAN", "FEV", "MAR", "ABR", "MAI", "JUN", "JUL", "AGO", "SET", "OUT", "NOV", "DEZ",
    ];

    const LONG_MONTHS: [&str; 12] = [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    const WEEKDAYS: [&str; 7] = [
        "Segunda-feira",
        "Terça-feira",
        "Quarta-feira",
        "Quinta-feira",
        "Sexta-feira",
        "Sábado",
        "Domingo",
    ];

    let parsed = || {
        let output = Command::new("date").arg("+%d|%m|%H:%M|%u").output().ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut fields = text.trim().split('|');
        let day = fields.next()?.parse::<u32>().ok()?;
        let month = fields.next()?.parse::<usize>().ok()?.checked_sub(1)?;
        let time = fields.next()?.to_owned();
        let weekday = fields.next()?.parse::<usize>().ok()?.checked_sub(1)?;
        Some(RailClock {
            day_month: format!("{day:02} {}", MONTHS.get(month)?),
            long_date: format!(
                "{}, {day} de {}",
                WEEKDAYS.get(weekday)?,
                LONG_MONTHS.get(month)?
            ),
            time,
        })
    };
    parsed().unwrap_or_else(|| RailClock {
        day_month: "-- ---".to_owned(),
        long_date: String::new(),
        time: "--:--".to_owned(),
    })
}
