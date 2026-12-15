//! Emails that an earlier finder, made of rules, was built on.

use mail_codes::find_code;

const CASES: &[(&str, &str, Option<&str>)] = &[
    ("Your verification code is 482913", "", Some("482913")),
    ("G-123456 is your Google verification code", "", Some("G-123456")),
    ("123456 is your Instagram code", "", Some("123456")),
    ("Slack confirmation code: ABC-DEF4", "", Some("ABC-DEF4")),
    ("Your promo code is SAVE20NOW", "", None),
    ("20% off: use code SPRING2026 at checkout", "", None),
    ("Your gift card code", "Redeem code 4821-9932 at checkout.", None),
    ("Confirm your account", "Enter iPhone15 in the device name field.", None),
    ("Your statement", "Account number 12345678 is now open.", None),
    ("Your order", "Your order code is 55210.", None),
    ("Sign in to Acme", "Use 1Password to sign in to your account.", None),
    ("Sign in to Acme", "Use Win11 to sign in to your account.", None),
    ("Your login code", "Use 1PASSWORD to sign in to your account.", None),
    ("Sign in to Acme", "Use this code aB39kd to sign in.", Some("aB39kd")),
    ("Your login code", "Use aB39kd to sign in.", Some("aB39kd")),
    ("Sign in to Acme", "Use aB39kd as your login code.", Some("aB39kd")),
    ("Your app verification code", "Please enter the verification code below.\n\n911110\n\nNote: it expires in 24 hours.", Some("911110")),
    ("DigitalOcean Verification Code", "Enter this 6 digit code on the sign in page to confirm your identity: 405742 If you receive", Some("405742")),
    ("Your single-use code", "Your single-use code is: 933871", Some("933871")),
    ("WhatsApp Verification Code: 659-964", "", Some("659-964")),
    ("Thanks! Your booking is confirmed at Roslin Beach Hotel", "Confirmation number: 5921760267 PIN code: 1391", None),
    ("Truworths acc - Discount Reminder", "Branch Code: 020909 Account Number: 060551151", None),
    ("Action needed: the uploaded build has issues", "ITMS-90683: Missing purpose string in Info.plist - Your app's code references APIs.", None),
    ("Ваш код: 123456 — your code: 654321", "", Some("654321")),
    ("Confirm your account", "To finish signing in, your verification code is “aB39kd”. Enter it on the original page.", Some("aB39kd")),
    ("Confirm your account", "Welcome back. Enter v7R-pQ8 to verify your email address and finish setup.", Some("v7R-pQ8")),
    ("Confirm your account", "Use 562810 to sign in to your account. This code is valid for 5 minutes.", Some("562810")),
    ("Confirm your account", "Use aB39kd to sign in to your account.", Some("aB39kd")),
    ("Confirm your account", "Use “v7R-pQ8” to sign in to your account.", Some("v7R-pQ8")),
    ("Confirm your account", "Your verification code is r7k2x and your account number is 827364.", Some("r7k2x")),
    ("Confirm your account", "Your verification code for device: Pixel8 is 482913.", Some("482913")),
    ("Confirm your account", "Your code is: 482913 (Request ID: AB12CD)", Some("482913")),
    ("Confirm your account", "Your code is 482913.Enter it now.", Some("482913")),
    ("Confirm your account", "v7RpQ8 is your sign-in code for Acme.", Some("v7RpQ8")),
    ("Confirm your account", "t63R5apq89 is the sign-in code for Acme.", Some("t63R5apq89")),
    ("Confirm your account", "v7RpQ8 is a verification code for Acme.", Some("v7RpQ8")),
    ("Confirm your account", "s6r9D8uAx5 is an authentication code for Acme.", Some("s6r9D8uAx5")),
];

#[test]
fn every_case_still_holds() {
    let wrong: Vec<String> = CASES
        .iter()
        .filter_map(|(subject, text, expected)| {
            let found = find_code(subject, &[text]).map(|found| found.code);
            (found.as_deref() != *expected)
                .then(|| format!("{subject:?} {text:?}: found {found:?}, not {expected:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_code_that_the_reading_limit_splits_is_not_shown() {
    let text = format!(
        "{}Your verification code is 1234567890123456",
        "\n".repeat(5_968)
    );
    assert_eq!(find_code("Your verification code", &[&text]), None);
}

#[test]
fn the_answer_says_which_text_holds_the_code() {
    let code = "Your sign-in code is 882308. It is valid for 5 minutes.";
    let found = |subject, texts: &[&str]| find_code(subject, texts).map(|found| found.text);
    assert_eq!(found("Sign in", &["Hello there.", code]), Some(Some(1)));
    assert_eq!(found("882308 is your sign-in code", &[]), Some(None));
}

#[test]
fn unspaced_cjk_codes_and_otp_header_are_found() {
    let cjk = find_code("安全验证", &["您的验证码482913请勿泄露，5分钟内有效。"]);
    assert_eq!(cjk.map(|f| f.code), Some("482913".to_string()));
    let hdr = mail_codes::find_code_in_headers(&[("OTP-Token", " 741 852 ")]);
    assert_eq!(hdr.map(|f| f.code), Some("741852".to_string()));
}
