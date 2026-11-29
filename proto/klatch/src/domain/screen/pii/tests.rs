//! Edge cases at the bounds of each personal data check: planted data that must be found next to clean text that must
//! not be. Each pair pins one bound (a length, a digit count, a class count, a token boundary).

use super::{contact, identifier, spoken_secret};
use crate::domain::screen::fold;

fn as_screened(text: &str) -> (String, String) {
    let f = fold(text);
    let n = f.to_ascii_lowercase();
    (f, n)
}

fn is_contact(text: &str) -> bool {
    let (f, n) = as_screened(text);
    contact(&f, &n)
}

fn is_identifier(text: &str) -> bool {
    let (f, n) = as_screened(text);
    identifier(&f, &n)
}

fn is_spoken_secret(text: &str) -> bool {
    let (f, n) = as_screened(text);
    spoken_secret(&f, &n)
}

#[test]
fn a_thirteen_digit_visa_number_is_a_card_and_twelve_digits_are_not() {
    assert!(is_identifier("pay with 4222222222222 today"));
    assert!(!is_identifier("pay with 422222222222 today"));
    assert!(!is_identifier("pay with 4222222222223 today"));
}

#[test]
fn an_international_number_needs_nine_digits() {
    assert!(is_contact("call +1 555 010 44 now"));
    assert!(!is_contact("call +1 555 010 4 now"));
}

#[test]
fn a_thirteen_digit_epoch_read_as_a_measure_is_not_a_phone_number() {
    assert!(!is_contact("started +1700000000000 ms ago"));
    assert!(is_contact("started +1700000000000 ago"));
}

#[test]
fn a_two_letter_top_level_domain_is_an_address_and_a_bare_dot_domain_is_not() {
    assert!(is_contact("mail jane@example.de please"));
    assert!(!is_contact("mail jane@.com please"));
    assert!(!is_contact("mail jane@example.d please"));
}

#[test]
fn a_street_prefix_needs_a_name_before_the_house_number() {
    assert!(is_contact("she lives at Calle Ejemplo 14"));
    assert!(!is_contact("she lives at Calle 14"));
    assert!(!is_contact("see Rue 5 here"));
}

#[test]
fn a_house_number_has_at_most_five_digits() {
    assert!(is_contact("send it to 12345 Birch Hollow Road"));
    assert!(!is_contact("send it to 123456 Birch Hollow Road"));
}

#[test]
fn an_iban_needs_ten_digits() {
    assert!(is_identifier("pay to NO12A34567890BC now"));
    assert!(!is_identifier("pay to NO12AB4567890BC now"));
}

#[test]
fn a_licence_value_needs_six_digits() {
    assert!(is_identifier("dl k20-41-18z on file"));
    assert!(!is_identifier("dl k20-41-1zz on file"));
}

#[test]
fn a_spoken_password_value_needs_three_character_classes() {
    assert!(is_spoken_secret("passwort: Hunter2xyz"));
    assert!(!is_spoken_secret("passwort: hunter2xyz"));
}

#[test]
fn a_number_inside_a_path_is_not_a_phone_number() {
    assert!(!is_contact("open /tmp/555-0142 now"));
    assert!(is_contact("open tmp 555-0142 now"));
}
