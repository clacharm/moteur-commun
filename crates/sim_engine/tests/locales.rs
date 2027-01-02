//! Chaque erreur du moteur a un texte dans chaque langue.
#![allow(clippy::unwrap_used)]

use sim_engine::{Error, LOCALES};
use sim_localization::Translations;

#[test]
fn every_error_is_translated() {
    let texts = Translations::new("en", LOCALES.iter().copied()).unwrap();
    assert_eq!(texts.problems(), []);
    for error in [
        Error::ClosedTime,
        Error::PastTarget,
        Error::DuplicateSystem,
        Error::UnknownSystem,
        Error::UnknownMachine,
        Error::UnknownBattery,
        Error::UnknownCircuit,
        Error::InvalidCooling,
        Error::NoMaintenance,
        Error::MaintenanceRunning,
        Error::UnknownSource,
        Error::InvalidSource,
        Error::UnknownStock,
        Error::TimeOverflow,
        Error::SequenceExhausted,
        Error::Running,
    ] {
        assert_ne!(texts.text("en", error.key(), &[]), error.key());
        assert_eq!(texts.text("fr", error.key(), &[]), error.to_string());
    }
}

#[test]
fn every_file_is_listed() {
    let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/locales")).unwrap();
    assert_eq!(files.count(), LOCALES.len());
}
