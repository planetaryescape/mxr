use mail_judge::{
    judge, judge_with_corrections, profile, Correction, Email, Headers, Pile, Reason, Relationship,
    Text,
};

struct Sample {
    from_address: &'static str,
    from_name: &'static str,
    subject: &'static str,
    headers: Headers,
    text: Text,
}

impl Sample {
    fn new(
        from_address: &'static str,
        from_name: &'static str,
        subject: &'static str,
        raw_headers: &str,
        body: &str,
    ) -> Self {
        Self {
            from_address,
            from_name,
            subject,
            headers: Headers::parse(raw_headers),
            text: Text::plain(body),
        }
    }

    fn email(&self) -> Email<'_> {
        Email {
            from_address: self.from_address,
            from_name: self.from_name,
            subject: self.subject,
            headers: &self.headers,
            text: &self.text,
            recipients: 1,
            files: &[],
        }
    }
}

struct Scenario {
    name: &'static str,
    corrected: Sample,
    target: Pile,
    comparable: Vec<Sample>,
    unlike: Vec<Sample>,
}

#[test]
fn multi_sender_learning_rubric_benchmark() {
    let you = Relationship::default();

    let scenarios = vec![
        Scenario {
            name: "shop-promos-vs-receipts-and-otp",
            corrected: Sample::new(
                "hello@northshop.example",
                "North Shop",
                "Spring homeware sale: 20% off",
                "List-Unsubscribe: <https://northshop.example/u>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                "Enjoy 20% off all lighting this week. Unsubscribe any time.",
            ),
            target: Pile::Notices,
            comparable: vec![
                Sample::new(
                    "hello@northshop.example",
                    "North Shop",
                    "Summer picks at North Shop",
                    "List-Unsubscribe: <https://northshop.example/u>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                    "New seasonal arrivals with 15% off for members. Unsubscribe any time.",
                ),
                Sample::new(
                    "hello@northshop.example",
                    "North Shop",
                    "Autumn catalogue is live",
                    "List-Unsubscribe: <https://northshop.example/u>\r\nX-Campaign-Id: aut-2026\r\n",
                    "Explore our latest home collection. Manage preferences or unsubscribe.",
                ),
                Sample::new(
                    "hello@northshop.example",
                    "North Shop",
                    "Winter clearance event",
                    "List-Unsubscribe: <https://northshop.example/u>\r\nPrecedence: bulk\r\n",
                    "Up to 30% off across the store. Unsubscribe here.",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "hello@northshop.example",
                    "North Shop",
                    "Your verification code is 492817",
                    "Auto-Submitted: auto-generated\r\n",
                    "Use code 492817 to sign in to your North Shop account. Valid for 10 minutes.",
                ),
                Sample::new(
                    "hello@northshop.example",
                    "North Shop",
                    "Security alert: new sign-in detected",
                    "Auto-Submitted: auto-generated\r\n",
                    "We noticed a new login from Berlin. Reset your password if this was not you.",
                ),
                Sample::new(
                    "hello@northshop.example",
                    "North Shop",
                    "Your order #48210 receipt",
                    "Auto-Submitted: auto-generated\r\n",
                    "Thank you for your order 48210. Total paid: £42.00.",
                ),
            ],
        },
        Scenario {
            name: "list-id-scoped-to-exact-list",
            corrected: Sample::new(
                "alice@community.example",
                "Alice",
                "[rust-berlin] Meetup agenda for March",
                "List-Id: Rust Berlin <rust-berlin.community.example>\r\nList-Unsubscribe: <mailto:leave@community.example>\r\n",
                "Here is the agenda for Thursday evening.",
            ),
            target: Pile::Messages,
            comparable: vec![
                Sample::new(
                    "bob@community.example",
                    "Bob",
                    "[rust-berlin] Lightning talks open",
                    "List-Id: Rust Berlin <rust-berlin.community.example>\r\nList-Unsubscribe: <mailto:leave@community.example>\r\n",
                    "Reply if you want a five minute slot next week.",
                ),
                Sample::new(
                    "claire@community.example",
                    "Claire",
                    "[rust-berlin] Venue change for April",
                    "List-Id: Rust Berlin <rust-berlin.community.example>\r\nList-Unsubscribe: <mailto:leave@community.example>\r\n",
                    "We moved to the larger room on the third floor.",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "alice@community.example",
                    "Alice",
                    "[jobs-berlin] Weekly job board",
                    "List-Id: Jobs Berlin <jobs-berlin.community.example>\r\nList-Unsubscribe: <mailto:leave@community.example>\r\n",
                    "Ten new openings posted this week.",
                ),
                Sample::new(
                    "alice@community.example",
                    "Alice",
                    "Invoice #104 for sponsorship",
                    "Auto-Submitted: auto-generated\r\n",
                    "Invoice number: 104\nAmount due: EUR 250.00",
                ),
            ],
        },
        Scenario {
            name: "recurring-status-template-numbers-collapsed",
            corrected: Sample::new(
                "ops@vendor-cloud.example",
                "Vendor Cloud Ops",
                "Weekly uptime report #41",
                "Auto-Submitted: auto-generated\r\n",
                "Service availability for week 41 was 99.98%. All regions green.",
            ),
            target: Pile::Newsletters,
            comparable: vec![
                Sample::new(
                    "ops@vendor-cloud.example",
                    "Vendor Cloud Ops",
                    "Weekly uptime report #42",
                    "Auto-Submitted: auto-generated\r\n",
                    "Service availability for week 42 was 99.99%. All regions green.",
                ),
                Sample::new(
                    "ops@vendor-cloud.example",
                    "Vendor Cloud Ops",
                    "Weekly uptime report #43",
                    "Auto-Submitted: auto-generated\r\n",
                    "Service availability for week 43 was 99.97%. Zero incidents.",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "ops@vendor-cloud.example",
                    "Vendor Cloud Ops",
                    "Action required: API token expires in 24 hours",
                    "Auto-Submitted: auto-generated\r\n",
                    "Security notice: rotate your production access token before tomorrow.",
                ),
                Sample::new(
                    "ops@vendor-cloud.example",
                    "Vendor Cloud Ops",
                    "Payment failed for invoice 9012",
                    "Auto-Submitted: auto-generated\r\n",
                    "Invoice number: 9012\nAmount due: USD 120.00\nPlease update your card.",
                ),
            ],
        },
        Scenario {
            name: "saas-announcements-vs-billing-and-security",
            corrected: Sample::new(
                "updates@linear-like.example",
                "LinearLike",
                "Introducing faster search and new shortcuts",
                "List-Unsubscribe: <https://linear-like.example/unsub>\r\nX-Campaign-Id: prod-q1\r\n",
                "Check out what we shipped this month. Unsubscribe from product updates.",
            ),
            target: Pile::Notices,
            comparable: vec![
                Sample::new(
                    "updates@linear-like.example",
                    "LinearLike",
                    "New mobile release and dark theme tweaks",
                    "List-Unsubscribe: <https://linear-like.example/unsub>\r\nX-Campaign-Id: prod-q2\r\n",
                    "See the highlights from our May release. Manage email preferences.",
                ),
                Sample::new(
                    "updates@linear-like.example",
                    "LinearLike",
                    "June changelog: custom views",
                    "List-Unsubscribe: <https://linear-like.example/unsub>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                    "Try custom views in your workspace today. Unsubscribe anytime.",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "updates@linear-like.example",
                    "LinearLike",
                    "Your login code is 812904",
                    "Auto-Submitted: auto-generated\r\n",
                    "Enter 812904 to verify your login. Expires in 5 minutes.",
                ),
                Sample::new(
                    "updates@linear-like.example",
                    "LinearLike",
                    "Receipt for your workspace subscription",
                    "Auto-Submitted: auto-generated\r\n",
                    "Invoice number: LL-882\nTotal paid: USD 48.00.",
                ),
            ],
        },
        Scenario {
            name: "direct-outreach-moved-to-newsletters",
            corrected: Sample::new(
                "sam@outreach-studio.example",
                "Sam Rivera",
                "Quick idea for your landing page",
                "X-Mailer: Apple Mail\r\n",
                "Hi Alex, I saw your site and had two thoughts. Want a quick call? Best, Sam",
            ),
            target: Pile::Newsletters,
            comparable: vec![
                Sample::new(
                    "sam@outreach-studio.example",
                    "Sam Rivera",
                    "Following up on my note",
                    "X-Mailer: Apple Mail\r\n",
                    "Hi Alex, bumping this to the top of your inbox. Free Tuesday? Best, Sam",
                ),
                Sample::new(
                    "sam@outreach-studio.example",
                    "Sam Rivera",
                    "One last check in",
                    "X-Mailer: Apple Mail\r\n",
                    "Hey Alex, let me know if this is on your radar next quarter. Cheers, Sam",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "maya@outreach-studio.example",
                    "Maya Lin",
                    "Quick question about the contract",
                    "X-Mailer: Apple Mail\r\n",
                    "Hi Alex, could you confirm section 4 before Friday? Thanks, Maya",
                ),
                Sample::new(
                    "sam@outreach-studio.example",
                    "Sam Rivera",
                    "Your verification code: 334190",
                    "Auto-Submitted: auto-generated\r\n",
                    "Use code 334190 to confirm access to the shared folder.",
                ),
            ],
        },
        Scenario {
            name: "bank-promo-vs-bank-fraud-alert",
            corrected: Sample::new(
                "mail@metrobank.example",
                "Metro Bank",
                "Earn 4.5% AER with our new savings account",
                "List-Unsubscribe: <https://metrobank.example/u>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                "Open a fixed saver today for a special bonus rate. Unsubscribe from offers.",
            ),
            target: Pile::Notices,
            comparable: vec![
                Sample::new(
                    "mail@metrobank.example",
                    "Metro Bank",
                    "Switch your ISA and get a £100 bonus",
                    "List-Unsubscribe: <https://metrobank.example/u>\r\nX-Campaign-Id: isa-spring\r\n",
                    "Limited time offer for existing customers. Manage marketing preferences.",
                ),
                Sample::new(
                    "mail@metrobank.example",
                    "Metro Bank",
                    "Travel rewards card: 0% foreign fees",
                    "List-Unsubscribe: <https://metrobank.example/u>\r\nPrecedence: bulk\r\n",
                    "Apply in five minutes. Unsubscribe from promotional emails.",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "mail@metrobank.example",
                    "Metro Bank",
                    "Card transaction alert: £640.00 at Electronics Ltd",
                    "Auto-Submitted: auto-generated\r\n",
                    "Suspicious activity detected on your card ending 4421. Confirm immediately.",
                ),
                Sample::new(
                    "mail@metrobank.example",
                    "Metro Bank",
                    "One-time passcode: 551908",
                    "Auto-Submitted: auto-generated\r\n",
                    "Your security code is 551908. Do not share this code with anyone.",
                ),
            ],
        },
        Scenario {
            name: "shipping-updates-same-sender",
            corrected: Sample::new(
                "dispatch@bookbarn.example",
                "Book Barn",
                "Your parcel #501 is on its way",
                "Auto-Submitted: auto-generated\r\n",
                "Your order 501 has been dispatched with Royal Mail. Track your parcel online.",
            ),
            target: Pile::Newsletters,
            comparable: vec![
                Sample::new(
                    "dispatch@bookbarn.example",
                    "Book Barn",
                    "Your parcel #502 is on its way",
                    "Auto-Submitted: auto-generated\r\n",
                    "Your order 502 has been dispatched with Royal Mail. Track your parcel online.",
                ),
                Sample::new(
                    "dispatch@bookbarn.example",
                    "Book Barn",
                    "Order #503 delivered today",
                    "Auto-Submitted: auto-generated\r\n",
                    "Your order 503 was delivered to your porch. Thank you for shopping with us.",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "dispatch@bookbarn.example",
                    "Book Barn",
                    "25% off hardcover classics this weekend",
                    "List-Unsubscribe: <https://bookbarn.example/u>\r\nX-Campaign-Id: sale-wknd\r\n",
                    "Big weekend sale! Save 25% on all classics. Unsubscribe here.",
                ),
                Sample::new(
                    "dispatch@bookbarn.example",
                    "Book Barn",
                    "Reset your Book Barn password",
                    "Auto-Submitted: auto-generated\r\n",
                    "Security notice: click below to reset your password. Code: 662019.",
                ),
            ],
        },
        Scenario {
            name: "german-newsletter-vs-german-invoice",
            corrected: Sample::new(
                "hallo@kaffeerost.example",
                "Kaffeerösterei Nord",
                "Neue Frühlingsröstung im Angebot",
                "List-Unsubscribe: <https://kaffeerost.example/abmelden>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                "15% Rabatt auf unsere neuen Bohnen diese Woche. Newsletter abbestellen.",
            ),
            target: Pile::Notices,
            comparable: vec![
                Sample::new(
                    "hallo@kaffeerost.example",
                    "Kaffeerösterei Nord",
                    "Sommer-Espresso jetzt probieren",
                    "List-Unsubscribe: <https://kaffeerost.example/abmelden>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                    "20% Rabatt für Stammkunden. Hier abmelden.",
                ),
                Sample::new(
                    "hallo@kaffeerost.example",
                    "Kaffeerösterei Nord",
                    "Herbstaktion: Filterkaffee Probierpaket",
                    "List-Unsubscribe: <https://kaffeerost.example/abmelden>\r\nX-Campaign-Id: herbst-26\r\n",
                    "Sonderangebot nur bis Sonntag. Abbestellen.",
                ),
            ],
            unlike: vec![
                Sample::new(
                    "hallo@kaffeerost.example",
                    "Kaffeerösterei Nord",
                    "Ihre Rechnung #KR-9921",
                    "Auto-Submitted: auto-generated\r\n",
                    "Rechnungsnummer: KR-9921\nGesamtbetrag: EUR 34,90.\nVielen Dank für Ihre Bestellung.",
                ),
                Sample::new(
                    "hallo@kaffeerost.example",
                    "Kaffeerösterei Nord",
                    "Ihr Bestätigungscode lautet 729104",
                    "Auto-Submitted: auto-generated\r\n",
                    "Geben Sie den Sicherheitscode 729104 ein, um sich anzumelden.",
                ),
            ],
        },
        Scenario {
            name: "dmarc-spoofed-sender-never-promoted-to-messages",
            corrected: Sample::new(
                "friend@studio-north.example",
                "Devon Cole",
                "Monthly studio notes",
                "List-Unsubscribe: <https://studio-north.example/u>\r\n",
                "Here are the photos from this month's exhibition. Unsubscribe any time.",
            ),
            target: Pile::Messages,
            comparable: vec![Sample::new(
                "friend@studio-north.example",
                "Devon Cole",
                "Next month's open studio dates",
                "List-Unsubscribe: <https://studio-north.example/u>\r\n",
                "Come by on Saturday afternoon. Unsubscribe any time.",
            )],
            unlike: vec![Sample::new(
                "friend@studio-north.example",
                "Devon Cole",
                "Urgent wire transfer request",
                "Authentication-Results: mx.example; dmarc=fail; spf=fail\r\nList-Unsubscribe: <https://studio-north.example/u>\r\n",
                "Please wire funds right away. Unsubscribe any time.",
            )],
        },
    ];

    let mut comp_total = 0usize;
    let mut comp_right = 0usize;
    let mut unlike_total = 0usize;
    let mut unlike_kept = 0usize;

    for scenario in &scenarios {
        let corr = Correction {
            profile: profile(&scenario.corrected.email(), &you),
            pile: scenario.target,
        };
        let list = [corr];

        for (idx, sample) in scenario.comparable.iter().enumerate() {
            comp_total += 1;
            let got = judge_with_corrections(&sample.email(), &you, &list);
            assert!(
                got.main.pile == scenario.target && got.main.reason == Some(Reason::Learned),
                "scenario {} comparable[{idx}] expected {:?} (Learned), got {:?} ({:?})",
                scenario.name,
                scenario.target,
                got.main.pile,
                got.main.reason
            );
            comp_right += 1;
        }

        for (idx, sample) in scenario.unlike.iter().enumerate() {
            unlike_total += 1;
            let base = judge(&sample.email(), &you);
            let got = judge_with_corrections(&sample.email(), &you, &list);
            assert!(
                got.main.pile == base.main.pile && got.main.reason != Some(Reason::Learned),
                "scenario {} unlike[{idx}] was altered! base={:?} ({:?}), after={:?} ({:?})",
                scenario.name,
                base.main.pile,
                base.main.reason,
                got.main.pile,
                got.main.reason
            );
            unlike_kept += 1;
        }
    }

    assert!(comp_total >= 18 && unlike_total >= 18);
    assert_eq!(comp_right, comp_total);
    assert_eq!(unlike_kept, unlike_total);
    eprintln!(
        "learning rubric: comparable {comp_right}/{comp_total} (100.0%), unlike unchanged {unlike_kept}/{unlike_total} (100.0%)"
    );
}
