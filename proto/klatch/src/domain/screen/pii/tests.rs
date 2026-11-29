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

// Survivors of the mutation run in #1856: each test fails on its mutant and passes on the detector as written.

#[test]
fn a_doubled_five_counts_as_one_in_the_luhn_sum() {
    assert!(is_identifier("card 5555 5555 5555 4444 on file"));
    assert!(!is_identifier("card 5555 5555 5555 4445 on file"));
}

#[test]
fn a_birth_date_in_the_two_thousands_is_a_date_of_birth() {
    assert!(is_identifier("DOB: 2005-03-14"));
    assert!(is_identifier("DOB: 14/03/2005"));
    assert!(!is_identifier("DOB: 2105-03-14"));
    assert!(!is_identifier("DOB: 1805-03-14"));
}

#[test]
fn a_diners_card_in_four_six_four_grouping_is_a_card() {
    assert!(is_identifier("card 3056 930902 5904 thanks"));
    assert!(!is_identifier("card 3056 93090 25904 thanks"));
    assert!(!is_identifier("card 3056 930902 5905 thanks"));
}

#[test]
fn an_eight_character_licence_is_a_licence_and_seven_is_not() {
    assert!(is_identifier("DL K1234567 on file"));
    assert!(!is_identifier("DL K123456 on file"));
}

#[test]
fn a_labelled_value_ending_at_the_twenty_eighth_byte_is_found() {
    // the label is followed by 24 bytes of words, then four digits that end at byte 28 of the window
    assert!(is_identifier("passport no. on file, it reads: 1234"));
    assert!(!is_identifier("passport no., on file, it reads: 1234"));
}

#[test]
fn an_international_number_spread_over_twenty_four_bytes_is_a_phone_number() {
    // nine digits, the last at byte 24 after the `+` (the screen folds a run of spaces to one, so dots pad it)
    assert!(is_contact("call +1 . 555 . 010 . 4 .... 4"));
    assert!(!is_contact("call +1 . 555 . 010 . 4 ..... 4"));
}

#[test]
fn a_street_word_needs_a_name_between_it_and_the_house_number() {
    assert!(is_contact("meet me at 22 Birch Road"));
    assert!(!is_contact("meet me at 22 Road"));
}

#[test]
fn a_card_grouping_after_a_number_at_the_start_is_a_list_not_a_card() {
    assert!(!is_identifier("1 4111 1111 1111 1111"));
    assert!(is_identifier("4111 1111 1111 1111"));
    assert!(!is_identifier("12 4111 1111 1111 1111"));
}

#[test]
fn a_github_no_reply_address_is_not_a_personal_address() {
    assert!(!is_contact("from 123+jane@users.noreply.github.com"));
    assert!(is_contact("from 123+jane@users.github.com"));
}

#[test]
fn a_plus_tag_does_not_make_a_personal_address_a_role_mailbox() {
    assert!(is_contact("write to jane+support@example.com"));
    assert!(!is_contact("write to support@example.com"));
}

// Extra bounds, each pinned by a pair just inside and just outside it.

#[test]
fn a_nineteen_digit_visa_number_is_a_card() {
    assert!(is_identifier("card 4111111111111111110 here"));
    assert!(!is_identifier("card 4111111111111111111 here"));
}

#[test]
fn mastercard_ends_at_2720() {
    assert!(is_identifier("card 2720 0000 0000 0005 here"));
    assert!(!is_identifier("card 2721 0000 0000 0004 here"));
}

#[test]
fn jcb_ends_at_3589() {
    assert!(is_identifier("card 3589 0000 0000 0003 here"));
    assert!(!is_identifier("card 3590 0000 0000 0000 here"));
}

#[test]
fn a_one_digit_day_and_month_make_a_date() {
    assert!(is_identifier("dob 7/6/1990"));
    assert!(is_identifier("dob 17/06/1990"));
    assert!(!is_identifier("dob 117/06/1990"));
}

#[test]
fn a_one_digit_month_after_the_year_makes_a_date() {
    assert!(is_identifier("dob 1990-6-17"));
    assert!(!is_identifier("dob 1990-617"));
}

#[test]
fn a_licence_value_ending_at_the_twenty_fourth_byte_is_found() {
    // the value ends at byte 24 after `dl`; the screen folds a run of spaces to one, so colons pad it
    let inside = format!("dl {}k1234567", ":".repeat(15));
    let outside = format!("dl {}k1234567", ":".repeat(16));
    assert!(is_identifier(&inside));
    assert!(!is_identifier(&outside));
}

#[test]
fn a_street_word_may_sit_four_words_after_the_house_number() {
    assert!(is_contact("at 22 Old Birch Hollow Road"));
    assert!(!is_contact("at 22 Old Mill Birch Hollow Road"));
}

#[test]
fn a_two_letter_name_word_is_part_of_a_street() {
    assert!(is_contact("at 12 Ox Lane"));
    assert!(!is_contact("at 12 X Lane"));
}

#[test]
fn a_house_number_takes_one_letter_after_it() {
    assert!(is_contact("at 12a Birch Road"));
    assert!(!is_contact("at 12ab Birch Road"));
}

#[test]
fn a_trailer_eighty_bytes_before_an_address_marks_it_as_commit_metadata() {
    // the trailer starts 80 bytes before the address; colons pad it (a run of spaces folds to one)
    let inside = format!("reviewed-by {} jane@example.com", ":".repeat(67));
    let outside = format!("reviewed-by {} jane@example.com", ":".repeat(68));
    assert!(!is_contact(&inside));
    assert!(is_contact(&outside));
}

#[test]
fn a_spoken_password_value_ending_at_the_fortieth_byte_is_found() {
    // the value ends at byte 40 after the word; equals signs pad it (a run of spaces folds to one)
    let inside = format!("passwort {}Hunter2x", "=".repeat(31));
    let outside = format!("passwort {}Hunter2x", "=".repeat(32));
    assert!(is_spoken_secret(&inside));
    assert!(!is_spoken_secret(&outside));
}

#[test]
fn a_bracketed_area_code_may_have_a_space_after_it() {
    assert!(is_contact("call (555) 010-4477"));
    assert!(is_contact("call (555)010-4477"));
    assert!(!is_contact("call (555)-010-4477"));
}

#[test]
fn a_bracketed_number_split_by_spaces_is_a_phone_number() {
    // `010 4477` alone is no local number, so only the bracketed reading finds this one
    assert!(is_contact("call (555) 010 4477"));
    assert!(!is_contact("call (555) 0104477"));
}

#[test]
fn a_month_name_and_a_year_next_to_a_birth_label_make_a_date() {
    assert!(is_identifier("born June 17, 1990"));
    assert!(is_identifier("dob: 3 März 2004"));
    assert!(!is_identifier("born June 17, 1890"));
    assert!(!is_identifier("born in 1990 in Ohio"));
}
