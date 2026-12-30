use std::collections::BTreeMap;

use coldplate_ipc::play::{InputValue, finely, from_fine};

#[derive(Default)]
pub struct Accepted(BTreeMap<String, f64>);

impl Accepted {
    pub fn set(&mut self, inputs: &[InputValue], id: &str, value: f64) -> bool {
        let Some(input) = inputs.iter().find(|input| input.id == id && input.active) else {
            return false;
        };
        let sampled = from_fine(finely(input.fitted(value)));
        self.0.insert(id.to_string(), sampled) != Some(sampled)
    }

    pub fn get(&self, id: &str) -> Option<f64> {
        self.0.get(id.strip_prefix("host/input/")?).copied()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_ipc::Unit;

    fn input(id: &str) -> InputValue {
        InputValue {
            id: id.into(),
            name: id.into(),
            active: true,
            unit: Unit::Percent,
            decimals: 0,
            minimum: 0.0,
            maximum: 100.0,
            startup: 25.0,
            restore: false,
            controls: Vec::new(),
            icon: String::new(),
        }
    }

    #[test]
    fn the_last_accepted_value_holds_until_a_sample_clears_it() {
        let inputs = [input("boost"), input("quiet")];
        let mut accepted = Accepted::default();
        assert_eq!(accepted.get("host/input/boost"), None);
        assert!(accepted.set(&inputs, "boost", 100.0));
        assert!(accepted.set(&inputs, "boost", 0.0));
        assert!(!accepted.set(&inputs, "boost", 0.4));
        assert!(!accepted.set(&inputs, "removed", 50.0));
        assert_eq!(accepted.get("host/input/boost"), Some(0.0));
        assert_eq!(accepted.get("host/input/quiet"), None);
        assert_eq!(accepted.get("host/input/removed"), None);
        assert_eq!(accepted.get("host/virtual/boost"), None);
        accepted.clear();
        assert_eq!(accepted.get("host/input/boost"), None);
    }
}
