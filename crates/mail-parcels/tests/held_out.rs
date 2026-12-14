//! Grades the finder on invented emails that the fit never saw.

use mail_parcels::{find_parcel, Email};
use serde::Deserialize;

#[derive(Deserialize)]
struct Item {
    kind: String,
    stage: Option<String>,
    sender: String,
    subject: String,
    text: String,
    tracking: Option<String>,
    order: Option<String>,
}

#[derive(Default)]
struct Share(usize, usize);

impl Share {
    fn add(&mut self, right: bool) {
        self.0 += usize::from(right);
        self.1 += 1;
    }

    fn percent(&self) -> usize {
        100 * self.0 / self.1
    }
}

fn same(found: Option<&str>, answer: &str) -> bool {
    let bare = |number: &str| {
        number
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase()
    };
    found.is_some_and(|found| bare(found) == bare(answer))
}

#[test]
fn most_parcels_are_found_with_their_stage_and_numbers() {
    let mut found = Share::default();
    let mut shown = Share::default();
    let mut stage = Share::default();
    let mut tracking = Share::default();
    let mut order = Share::default();
    for line in include_str!("held-out.jsonl").lines() {
        let item: Item =
            serde_json::from_str(line).expect("invariant: the file holds valid emails");
        let parcel = find_parcel(&Email {
            sender: &item.sender,
            subject: &item.subject,
            texts: &[&item.text],
        });
        let is_parcel = item.kind == "p";
        if is_parcel {
            found.add(parcel.is_some());
        }
        let Some(parcel) = parcel else { continue };
        shown.add(is_parcel);
        if !is_parcel {
            continue;
        }
        let said = format!("{:?}", parcel.stage).to_lowercase();
        stage.add(Some(said) == item.stage);
        if let Some(number) = &item.tracking {
            tracking.add(same(parcel.tracking.as_deref(), number));
        }
        if let Some(number) = &item.order {
            order.add(same(parcel.order.as_deref(), number));
        }
    }
    for (name, share, floor) in [
        ("parcels found", found, 88),
        ("right when shown", shown, 90),
        ("stage", stage, 80),
        ("tracking number", tracking, 90),
        ("order number", order, 90),
    ] {
        let percent = share.percent();
        println!("{name}: {percent}% of {}", share.1);
        assert!(
            percent >= floor,
            "{name}: {percent}%, the floor is {floor}%"
        );
    }
}
