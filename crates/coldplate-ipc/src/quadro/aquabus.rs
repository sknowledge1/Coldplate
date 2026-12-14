pub const LINK_READINGS: usize = 5;
pub const QUADRO_FANS: usize = 4;
const FIRST_SLOTS: [usize; 2] = [4, 8];
const RPM_SPREAD: f64 = 10.0;
const RPM_SHARE: f64 = 0.01;
const VOLT_SPREAD: f64 = 0.1;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FanReading {
    pub rpm: Option<f64>,
    pub volts: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub aquaero: usize,
    pub first_slot: usize,
}

fn same(quadro: FanReading, aquaero: FanReading) -> bool {
    let (Some(a), Some(b)) = (quadro.rpm, aquaero.rpm) else {
        return false;
    };
    if (a - b).abs() > RPM_SPREAD.max(a.max(b) * RPM_SHARE) {
        return false;
    }
    match (quadro.volts, aquaero.volts) {
        (Some(a), Some(b)) => (a - b).abs() <= VOLT_SPREAD,
        _ => true,
    }
}

fn mirrors(quadro: &[FanReading], aquaero: &[FanReading], first: usize) -> bool {
    quadro.len() == QUADRO_FANS
        && quadro
            .iter()
            .any(|fan| fan.rpm.is_some_and(|rpm| rpm > 0.0))
        && aquaero
            .get(first..first + QUADRO_FANS)
            .is_some_and(|slots| quadro.iter().zip(slots).all(|(q, a)| same(*q, *a)))
}

fn held(quadro: &[Vec<FanReading>], aquaero: &[Vec<FanReading>], first: usize) -> bool {
    quadro.len() >= LINK_READINGS
        && aquaero.len() >= LINK_READINGS
        && quadro
            .iter()
            .rev()
            .zip(aquaero.iter().rev())
            .take(LINK_READINGS)
            .all(|(q, a)| mirrors(q, a, first))
}

pub fn links(
    quadros: &[Vec<Vec<FanReading>>],
    aquaeros: &[Vec<Vec<FanReading>>],
) -> Vec<Option<Link>> {
    let found: Vec<Vec<Link>> = quadros
        .iter()
        .map(|quadro| {
            aquaeros
                .iter()
                .enumerate()
                .flat_map(|(aquaero, readings)| {
                    FIRST_SLOTS
                        .into_iter()
                        .filter(|&first| held(quadro, readings, first))
                        .map(move |first_slot| Link {
                            aquaero,
                            first_slot,
                        })
                })
                .collect()
        })
        .collect();
    found
        .iter()
        .map(|links| match links.as_slice() {
            [link] if found.iter().filter(|other| other.contains(link)).count() == 1 => Some(*link),
            _ => None,
        })
        .collect()
}
