import Foundation

public enum SampleMailboxProvider {
    public static let workAccountID = "11111111-1111-4111-8111-111111111111"
    public static let personalAccountID = "22222222-2222-4222-8222-222222222222"

    public static func accounts() -> [MxrAccountSummary] {
        [
            MxrAccountSummary(
                id: workAccountID,
                name: "Work",
                email: "bk@studio.example",
                provider: "gmail",
                tag: "W",
                color_slot: "sky"
            ),
            MxrAccountSummary(
                id: personalAccountID,
                name: "Personal",
                email: "bk@personal.example",
                provider: "imap",
                tag: "P",
                color_slot: "amber"
            )
        ]
    }

    public static func freshness() -> MxrFreshnessData {
        let now = Date()
        return MxrFreshnessData(
            generated_at: now,
            newest_message_at: now.addingTimeInterval(-240),
            stale_after_secs: 900,
            accounts: [
                MxrAccountFreshness(
                    account_id: workAccountID,
                    account_name: "Work",
                    label: "bk@studio.example",
                    newest_message_at: now.addingTimeInterval(-240),
                    last_sync_ok_at: now.addingTimeInterval(-60),
                    sync_in_progress: false,
                    health: "ok"
                ),
                MxrAccountFreshness(
                    account_id: personalAccountID,
                    account_name: "Personal",
                    label: "bk@personal.example",
                    newest_message_at: now.addingTimeInterval(-1800),
                    last_sync_ok_at: now.addingTimeInterval(-90),
                    sync_in_progress: false,
                    health: "ok"
                )
            ]
        )
    }

    public static func codes() -> [MxrOneTimeCode] {
        let now = Date()
        return [
            MxrOneTimeCode(
                code: "482913",
                current: true,
                expires_at: now.addingTimeInterval(480),
                received_at: now.addingTimeInterval(-420),
                sender_name: "GitHub",
                sender_host: "github.com",
                sender_email: "noreply@github.com",
                subject: "Your GitHub verification code",
                account_id: workAccountID,
                message_id: "msg-code-1",
                thread_id: "thr-code-1"
            )
        ]
    }

    public static func nowData() -> MxrNowData {
        let now = Date()
        let patRow = MxrDeskRow(
            lane: "owed",
            account_id: workAccountID,
            thread_id: "thr-pat-rustconf",
            message_id: "msg-pat-2",
            message_ids: ["msg-pat-1", "msg-pat-2"],
            counterparty_email: "pat@studio.example",
            counterparty_name: "Pat Colleague",
            subject: "RustConf 2026 invite",
            reason: "Pat asked you to confirm by Friday",
            since: now.addingTimeInterval(-7200),
            age_seconds: 7200,
            overdue: false,
            unread: true,
            starred: false
        )
        let wendyRow = MxrDeskRow(
            lane: "owed",
            account_id: workAccountID,
            thread_id: "thr-wendy-api",
            message_id: "msg-wendy-1",
            message_ids: ["msg-wendy-1"],
            counterparty_email: "wendy@platform.example",
            counterparty_name: "Wendy Data",
            subject: "API design discussion for sync cursors",
            reason: "Usually replies in a day",
            since: now.addingTimeInterval(-86400),
            age_seconds: 86400,
            overdue: true,
            unread: true,
            starred: true
        )
        let dueTodos = todos().now.prefix(2).map { MxrNowTodoItem(todo: $0, why: $0.why) }
        return MxrNowData(
            generated_at: now,
            header: "Now",
            headline: "Four things need you.",
            people: MxrNowPeopleData(
                rows: [
                    MxrNowPersonItem(row: patRow, why: "Pat asked if you can confirm by Friday."),
                    MxrNowPersonItem(row: wendyRow, why: "Waiting on your feedback on cursor replay.")
                ],
                total: 4,
                split: MxrPeopleSplit(write_with: 4, others: 0),
                more_line: "2 more in Messages"
            ),
            due_soon: MxrNowDueData(
                todos: Array(dueTodos),
                total: 5,
                more_line: "3 more in To do"
            ),
            updates: MxrNowUpdatesCard(
                message_count: 9,
                source_count: 6,
                line: "9 updates from 6 sources",
                since: now.addingTimeInterval(-14400),
                thread_ids: ["thr-upd-1", "thr-upd-2"],
                title: "Updates",
                cut_label: "16:30 digest",
                headline: "2 need a look, 3 changed",
                lines: updates().needs_a_look
            ),
            reading: MxrNowReadingPick(
                account_id: personalAccountID,
                message_id: "msg-read-1",
                thread_id: "thr-read-1",
                sender_email: "editors@changelog.example",
                sender_name: "The Changelog",
                subject: "The state of Rust in 2026, and why async finally feels finished",
                date: now.addingTimeInterval(-28800),
                why: "You finish 85% of issues from The Changelog."
            ),
            not_now: "Not now: 6 more issues in Reading this week",
            item_count: 4
        )
    }

    public static func messages() -> MxrMessagesData {
        let now = Date()
        let pat = MxrMessagesRow(
            id: "person:pat@studio.example",
            account_id: workAccountID,
            band: "your_turn",
            title: "Pat Colleague",
            person: MxrPersonRef(id: "person:pat@studio.example", name: "Pat Colleague", addresses: ["pat@studio.example"]),
            closeness: "close",
            your_turn: true,
            last_at: now.addingTimeInterval(-7200),
            turn_since: now.addingTimeInterval(-7200),
            preview: MxrMessagesPreview(kind: "ask", text: "I asked my manager and they will cover the ticket. Can you confirm by Friday?"),
            topics: [
                MxrMessagesTopic(
                    account_id: workAccountID,
                    thread_id: "thr-pat-rustconf",
                    subject: "RustConf 2026 invite",
                    state: "your_turn",
                    last_at: now.addingTimeInterval(-7200),
                    message_count: 2,
                    message_ids: ["msg-pat-1", "msg-pat-2"],
                    reply_to_message_id: "msg-pat-2"
                )
            ],
            pace_label: "Usually replies in a day",
            overdue: false,
            pinned: false,
            unread: true,
            why: "Pat asked you to confirm by Friday"
        )
        let wendy = MxrMessagesRow(
            id: "person:wendy@platform.example",
            account_id: workAccountID,
            band: "your_turn",
            title: "Wendy Data",
            person: MxrPersonRef(id: "person:wendy@platform.example", name: "Wendy Data", addresses: ["wendy@platform.example"]),
            closeness: "regular",
            your_turn: true,
            last_at: now.addingTimeInterval(-86400),
            turn_since: now.addingTimeInterval(-86400),
            preview: MxrMessagesPreview(kind: "ask", text: "Does boot_id plus sequence cover reconnect gaps without full snapshots?"),
            topics: [
                MxrMessagesTopic(
                    account_id: workAccountID,
                    thread_id: "thr-wendy-api",
                    subject: "API design discussion for sync cursors",
                    state: "your_turn",
                    last_at: now.addingTimeInterval(-86400),
                    message_count: 3,
                    message_ids: ["msg-wendy-1"],
                    reply_to_message_id: "msg-wendy-1"
                )
            ],
            pace_label: "Past your usual pace",
            overdue: true,
            pinned: false,
            unread: true,
            why: "You wrote 9 times this year"
        )
        let maya = MxrMessagesRow(
            id: "person:maya@family.example",
            account_id: personalAccountID,
            band: "pinned",
            title: "Maya Ortiz",
            person: MxrPersonRef(id: "person:maya@family.example", name: "Maya Ortiz", addresses: ["maya@family.example"]),
            closeness: "close",
            your_turn: false,
            last_at: now.addingTimeInterval(-259200),
            preview: MxrMessagesPreview(kind: "latest", text: "Flight lands at 15:20 at Heathrow T5. See you Saturday."),
            topics: [
                MxrMessagesTopic(
                    account_id: personalAccountID,
                    thread_id: "thr-maya-visit",
                    subject: "Saturday arrival details",
                    state: "waiting",
                    last_at: now.addingTimeInterval(-259200),
                    message_count: 4,
                    message_ids: ["msg-maya-1"],
                    reply_to_message_id: "msg-maya-1"
                )
            ],
            pinned: true,
            unread: false,
            why: "Pinned person"
        )
        let iris = MxrMessagesRow(
            id: "person:iris@design.example",
            account_id: workAccountID,
            band: "recent",
            title: "Iris Chen",
            person: MxrPersonRef(id: "person:iris@design.example", name: "Iris Chen", addresses: ["iris@design.example"]),
            closeness: "regular",
            your_turn: false,
            last_at: now.addingTimeInterval(-432000),
            preview: MxrMessagesPreview(kind: "you", text: "Sent the updated dark theme tokens over."),
            topics: [
                MxrMessagesTopic(
                    account_id: workAccountID,
                    thread_id: "thr-iris-tokens",
                    subject: "Night Desk color palette check",
                    state: "waiting",
                    last_at: now.addingTimeInterval(-432000),
                    message_count: 2,
                    message_ids: ["msg-iris-1"],
                    reply_to_message_id: "msg-iris-1"
                )
            ],
            unread: false,
            why: "You wrote 6 times in the last month"
        )
        return MxrMessagesData(
            generated_at: now,
            header: "Messages",
            your_turn: [pat, wendy],
            your_turn_split: MxrPeopleSplit(write_with: 2, others: 0),
            pinned: [maya],
            recent: [iris],
            quiet: [],
            recent_total: 1,
            quiet_total: 0,
            matched: 4,
            row_count: 4,
            thread_count: 4
        )
    }

    public static func personPage(for row: MxrMessagesRow) -> MxrPersonPageData {
        let now = Date()
        let topic = row.topics.first ?? MxrMessagesTopic(
            account_id: row.account_id,
            thread_id: "thr-pat-rustconf",
            subject: "Conversation",
            last_at: now,
            reply_to_message_id: "msg-pat-2"
        )
        let messages = [
            MxrConversationMessage(
                message_id: "msg-earlier-\(row.id)",
                from: MxrAddress(name: row.title, email: row.primaryEmail),
                from_me: false,
                date: now.addingTimeInterval(-172800),
                text: "Quick note before I book travel. Are you still planning to join the Thursday workshop session?"
            ),
            MxrConversationMessage(
                message_id: topic.reply_to_message_id,
                from: MxrAddress(name: row.title, email: row.primaryEmail),
                from_me: false,
                date: row.last_at,
                text: row.preview?.text ?? "Let me know what works best for you this week.",
                attachments: topic.thread_id == "thr-pat-rustconf" ? [
                    MxrConversationAttachment(attachment_id: "att-1", filename: "schedule-2026.pdf", size_bytes: 86016)
                ] : []
            )
        ]
        return MxrPersonPageData(
            row: row,
            relationship_line: "You have written 14 times since 2024. Usually replies in a day.",
            header_line: row.why,
            topics: row.topics,
            conversation: MxrConversationData(
                account_id: row.account_id,
                thread_id: topic.thread_id,
                subject: topic.subject,
                shape: topic.shape,
                state: topic.state,
                messages: messages,
                earlier_count: 0,
                composer: MxrComposerHint(
                    label: "Reply to \(row.title)",
                    reply_to_message_id: topic.reply_to_message_id,
                    reply_all: false
                )
            )
        )
    }

    public static func todos() -> MxrTodoRunwayData {
        let now = Date()
        let overdue1 = MxrTodoItem(
            id: "todo-1",
            account_id: workAccountID,
            kind: "bill",
            verb: "Pay",
            title: "Pay invoice 2847",
            counterparty: "Frank Billing",
            person_label: "Frank Billing",
            amount: MxrAmount(minor: 1500000, currency: "USD", display: "$15,000"),
            due_at: now.addingTimeInterval(-172800),
            when_label: "2d overdue",
            overdue: true,
            thread_id: "thr-inv-2847",
            source_message_id: "msg-inv-2847",
            source_date: now.addingTimeInterval(-518400),
            unread: true
        )
        let overdue2 = MxrTodoItem(
            id: "todo-2",
            account_id: personalAccountID,
            kind: "document",
            verb: "Return",
            title: "Return signed lease renewal form",
            counterparty: "Acme Lettings",
            person_label: "Acme Lettings",
            due_at: now.addingTimeInterval(-86400),
            when_label: "Yesterday",
            overdue: true,
            thread_id: "thr-lease-1",
            source_message_id: "msg-lease-1",
            source_date: now.addingTimeInterval(-432000),
            unread: true
        )
        let today1 = MxrTodoItem(
            id: "todo-3",
            account_id: workAccountID,
            kind: "rsvp",
            verb: "Confirm",
            title: "Confirm RustConf speaker ticket",
            counterparty: "Pat Colleague",
            person_label: "Pat Colleague",
            due_at: now.addingTimeInterval(14400),
            when_label: "Today",
            overdue: false,
            thread_id: "thr-pat-rustconf",
            source_message_id: "msg-pat-2",
            source_date: now.addingTimeInterval(-7200),
            unread: true
        )
        let upcoming1 = MxrTodoItem(
            id: "todo-4",
            account_id: workAccountID,
            kind: "promise",
            verb: "Send",
            title: "Send Q1 architecture review notes",
            counterparty: "Wendy Data",
            person_label: "Wendy Data",
            due_at: now.addingTimeInterval(259200),
            when_label: "Mon",
            overdue: false,
            thread_id: "thr-wendy-api",
            source_message_id: "msg-wendy-1",
            source_date: now.addingTimeInterval(-86400),
            unread: false
        )
        let later1 = MxrTodoItem(
            id: "todo-5",
            account_id: personalAccountID,
            kind: "renewal",
            verb: "Review",
            title: "Review home insurance renewal quote",
            counterparty: "Harbour Mutual",
            person_label: "Harbour Mutual",
            due_at: now.addingTimeInterval(1209600),
            when_label: "In 2 weeks",
            overdue: false,
            unread: false
        )
        return MxrTodoRunwayData(
            generated_at: now,
            header: "To do",
            headline: "2 overdue, 1 due today",
            now: [overdue1, overdue2, today1],
            coming_up: [MxrTodoWeek(week_start: "2026-12-21", label: "Next week", todos: [upcoming1])],
            later: [later1],
            whenever: [],
            done_this_week: []
        )
    }

    public static func updates() -> MxrUpdatesDigestData {
        let now = Date()
        return MxrUpdatesDigestData(
            generated_at: now,
            header: "Updates",
            cut: MxrUpdatesCut(at: now, label: "16:30 digest", title: "Afternoon digest", next_label: "08:30"),
            headline: "9 updates from 6 sources",
            message_count: 9,
            source_count: 6,
            needs_a_look: [
                MxrUpdateLine(
                    id: "upd-parcel",
                    section: "needs_a_look",
                    account_id: personalAccountID,
                    source_key: "kestrel-books",
                    source_name: "Kestrel Books",
                    sender_email: "orders@kestrelbooks.example",
                    fact: "Parcel out for delivery today via DPD",
                    signal: "needs_you",
                    count: 1,
                    latest_thread_id: "thr-upd-1",
                    latest_at: now.addingTimeInterval(-1800),
                    unread: true,
                    tracker: MxrUpdateTracker(
                        kind: "parcel",
                        state: "out_for_delivery",
                        state_label: "Out for delivery",
                        outcome: "progress",
                        detail: "Arrives today · DPD 1Z49281",
                        tracking_number: "DPD 1Z49281"
                    ),
                    why: "Active parcel delivery arriving today"
                ),
                MxrUpdateLine(
                    id: "upd-github",
                    section: "needs_a_look",
                    account_id: workAccountID,
                    source_key: "github-ci",
                    source_name: "GitHub",
                    sender_email: "notifications@github.com",
                    fact: "Build #489 failed on main at integration tests",
                    signal: "anomaly",
                    count: 2,
                    latest_thread_id: "thr-upd-2",
                    latest_at: now.addingTimeInterval(-3600),
                    unread: true,
                    why: "Build failure on main branch"
                )
            ],
            changed: [
                MxrUpdateLine(
                    id: "upd-linear",
                    section: "changed",
                    account_id: workAccountID,
                    source_key: "linear",
                    source_name: "Linear",
                    sender_email: "notifications@linear.app",
                    fact: "3 issues assigned to you for sprint 24",
                    signal: "changed",
                    count: 3,
                    latest_at: now.addingTimeInterval(-10800),
                    unread: true,
                    why: "Automated workspace update"
                )
            ],
            routine: [
                MxrUpdateLine(
                    id: "upd-cloudflare",
                    section: "routine",
                    account_id: workAccountID,
                    source_key: "cloudflare",
                    source_name: "Cloudflare",
                    sender_email: "noreply@cloudflare.com",
                    fact: "Weekly analytics summary for mxr.sh",
                    signal: "routine",
                    count: 1,
                    latest_at: now.addingTimeInterval(-21600),
                    unread: false,
                    why: "Routine weekly report"
                )
            ],
            selection_token: "sample-digest-token"
        )
    }

    public static func reading() -> MxrReadingEditionData {
        let now = Date()
        let item1 = MxrReadingItem(
            item_key: "msg-read-1:0",
            account_id: personalAccountID,
            message_id: "msg-read-1",
            thread_id: "thr-read-1",
            title: "The state of Rust in 2026, and why async finally feels finished",
            standfirst: "Ergonomic async closures, faster incremental linkers, and calmer compiler diagnostics across large workspaces.",
            source: "The Changelog",
            sender_email: "editors@changelog.example",
            words: 1950,
            minutes: 8,
            arrived_at: now.addingTimeInterval(-28800),
            why: "You finish 85% of issues from The Changelog."
        )
        let item2 = MxrReadingItem(
            item_key: "msg-read-2:0",
            account_id: personalAccountID,
            message_id: "msg-read-2",
            thread_id: "thr-read-2",
            title: "Issue 571: Zero-copy SQLite readers and local-first sync patterns",
            standfirst: "A tour through WAL checkpoints, FTS5 ranking, and designing apps that feel instant offline.",
            source: "This Week in Rust",
            sender_email: "editors@twir.example",
            words: 1400,
            minutes: 6,
            arrived_at: now.addingTimeInterval(-90000),
            why: "Subscribed newsletter"
        )
        let later1 = MxrReadingItem(
            item_key: "msg-read-3:0",
            account_id: personalAccountID,
            message_id: "msg-read-3",
            thread_id: "thr-read-3",
            title: "Why typography carries software more than chrome ever could",
            standfirst: "How variable fonts and calm contrast ratios make long reading sessions effortless on glass.",
            source: "Editorial Craft",
            sender_email: "notes@editorial.example",
            words: 2200,
            minutes: 9,
            arrived_at: now.addingTimeInterval(-259200),
            why: "Saved to Later",
            on_later: true
        )
        return MxrReadingEditionData(
            generated_at: now,
            header: "Reading",
            bands: [
                MxrReadingBandGroup(band: "since_last_visit", label: "Tonight's edition", items: [item1, item2])
            ],
            later: [later1],
            later_count: 1,
            pace_wpm: 240
        )
    }

    public static func readingDetail(for item: MxrReadingItem) -> MxrReadingItemDetail {
        MxrReadingItemDetail(
            item: item,
            paragraphs: [
                MxrReadingParagraph(
                    kind: "text",
                    text: item.standfirst ?? "A calm reading edition stripped of newsletter chrome and tracking pixels."
                ),
                MxrReadingParagraph(
                    kind: "heading",
                    text: "Designing software that respects attention"
                ),
                MxrReadingParagraph(
                    kind: "text",
                    text: "Most email apps treat a 2,000-word essay the same way they treat a two-factor sign-in code. Separating reading into a quiet evening edition lets you finish pieces when you actually have time, without guilt or unread counts shouting at you."
                ),
                MxrReadingParagraph(
                    kind: "quote",
                    text: "Dense where you work, generous where you read."
                ),
                MxrReadingParagraph(
                    kind: "text",
                    text: "When you reach the end of an issue, let it go or save it to Later. Every highlight and position stays anchored to the daemon so your phone and laptop stay in step."
                )
            ],
            minutes_left: item.minutes
        )
    }

    public static func records() -> MxrRecordLedgerData {
        let now = Date()
        let rec1 = MxrRecordItem(
            id: "rec-1",
            account_id: workAccountID,
            kind: "invoice",
            kind_label: "Invoice",
            issuer: "Frank Billing",
            title: "Invoice 2847 · Q4 Infrastructure",
            reference: "INV-2847",
            reference_label: "Invoice number",
            amount: MxrAmount(minor: 1500000, currency: "USD", display: "$15,000.00"),
            date: now.addingTimeInterval(-518400),
            checked: true,
            detail_line: "Invoice 2847 · due Fri",
            why: "Matched invoice pattern from Frank Billing",
            thread_id: "thr-inv-2847",
            fields: [
                MxrRecordField(field: "issuer", label: "Issuer", value: "Frank Billing", copy: "Frank Billing"),
                MxrRecordField(field: "reference", label: "Invoice number", value: "INV-2847", copy: "INV-2847"),
                MxrRecordField(field: "amount", label: "Total", value: "$15,000.00", copy: "15000.00")
            ]
        )
        let rec2 = MxrRecordItem(
            id: "rec-2",
            account_id: personalAccountID,
            kind: "receipt",
            kind_label: "Receipt",
            issuer: "Kestrel Books",
            title: "Order #KB-9042",
            reference: "KB-9042",
            reference_label: "Order number",
            amount: MxrAmount(minor: 4250, currency: "GBP", display: "£42.50"),
            date: now.addingTimeInterval(-172800),
            checked: true,
            detail_line: "Receipt · 2 books",
            why: "Receipt email from Kestrel Books",
            thread_id: "thr-upd-1",
            fields: [
                MxrRecordField(field: "issuer", label: "Merchant", value: "Kestrel Books", copy: "Kestrel Books"),
                MxrRecordField(field: "reference", label: "Order", value: "KB-9042", copy: "KB-9042"),
                MxrRecordField(field: "amount", label: "Paid", value: "£42.50", copy: "42.50")
            ]
        )
        let rec3 = MxrRecordItem(
            id: "rec-3",
            account_id: personalAccountID,
            kind: "booking",
            kind_label: "Booking",
            issuer: "British Airways",
            title: "London Heathrow to Lisbon",
            reference: "X9K4P2",
            reference_label: "Booking ref",
            amount: MxrAmount(minor: 28400, currency: "GBP", display: "£284.00"),
            date: now.addingTimeInterval(-864000),
            checked: true,
            detail_line: "Booking ref X9K4P2",
            why: "Flight confirmation from British Airways",
            fields: [
                MxrRecordField(field: "reference", label: "Booking ref", value: "X9K4P2", copy: "X9K4P2"),
                MxrRecordField(field: "amount", label: "Fare", value: "£284.00", copy: "284.00")
            ]
        )
        return MxrRecordLedgerData(
            header: "Archive",
            total: 3,
            matching: 3,
            records: [rec1, rec2, rec3],
            months: [
                MxrRecordMonth(
                    month: "2026-12",
                    label: "December 2026",
                    count: 3,
                    totals: [
                        MxrAmount(minor: 1500000, currency: "USD", display: "$15,000.00"),
                        MxrAmount(minor: 32650, currency: "GBP", display: "£326.50")
                    ]
                )
            ]
        )
    }

    public static func subscriptions() -> MxrRecordSubscriptionsData {
        let now = Date()
        return MxrRecordSubscriptionsData(
            header: "Subscriptions",
            subscriptions: [
                MxrRecordSubscription(
                    id: "sub-1",
                    account_id: personalAccountID,
                    issuer: "Cloud Hosting",
                    title: "Cloud Hosting Pro",
                    cadence: "monthly",
                    cadence_label: "monthly",
                    amount: MxrAmount(minor: 1499, currency: "GBP", display: "£14.99"),
                    yearly_cost: MxrAmount(minor: 17988, currency: "GBP", display: "£179.88"),
                    last_charge: now.addingTimeInterval(-2073600),
                    next_expected: now.addingTimeInterval(432000),
                    status: "active",
                    status_reason: "Renews in 5 days",
                    price_changes: [
                        MxrPriceChange(
                            date: now.addingTimeInterval(-2073600),
                            from: MxrAmount(minor: 1199, currency: "GBP", display: "£11.99"),
                            to: MxrAmount(minor: 1499, currency: "GBP", display: "£14.99"),
                            label: "was £11.99"
                        )
                    ],
                    record_id: "rec-2"
                )
            ],
            live: 1,
            ended: 0
        )
    }

    public static func arrivals() -> MxrArrivalsData {
        let now = Date()
        return MxrArrivalsData(
            generated_at: now,
            since: now.addingTimeInterval(-21600),
            until: now,
            since_label: "18:10",
            total: 23,
            counts: [
                MxrArrivalCount(bucket: "messages", count: 3, label: "Messages"),
                MxrArrivalCount(bucket: "updates", count: 12, label: "Updates"),
                MxrArrivalCount(bucket: "reading", count: 8, label: "Reading")
            ],
            line: "23 arrived since 18:10 · 3 Messages · 12 Updates · 8 Reading",
            not_sure: [
                MxrNotSureItem(
                    account_id: workAccountID,
                    message_id: "msg-notsure-1",
                    thread_id: "thr-notsure-1",
                    sender_email: "uma@studio.example",
                    sender_name: "Uma Designer",
                    subject: "Portfolio review request",
                    mode: "messages",
                    line: "First email from uma@studio.example",
                    choices: [
                        MxrMoveChoice(mode: "messages", label: "Messages", key: "m"),
                        MxrMoveChoice(mode: "todo", label: "To do", key: "t"),
                        MxrMoveChoice(mode: "updates", label: "Updates", key: "u"),
                        MxrMoveChoice(mode: "reading", label: "Reading", key: "r"),
                        MxrMoveChoice(mode: "archive", label: "Archive", key: "a")
                    ]
                )
            ],
            not_sure_line: "1 needs sorting"
        )
    }

    public static func corrections() -> [MxrCorrectionItem] {
        [
            MxrCorrectionItem(
                id: 1,
                account_id: workAccountID,
                scope: "sender",
                sender_email: "receipts@stripe.com",
                from_mode: "updates",
                to_mode: "archive",
                rule: "sender rule",
                source: "move",
                created_at: Date().addingTimeInterval(-86400)
            )
        ]
    }

    static let familyLabel = MxrMessageLabel(id: "lbl-family", name: "Family", color: "#69d7a1")
    static let workLabel = MxrMessageLabel(id: "lbl-work", name: "Work", color: "#5cd5fc")
    static let receiptsLabel = MxrMessageLabel(id: "lbl-receipts", name: "Receipts", color: "#f8ca65")
    static let categoryByThread = ["thr-maya-visit": "cat-travel", "thr-inv-2847": "cat-money"]

    static func inboxRows() -> [MxrMessageRow] {
        let now = Date()
        return [
            MxrMessageRow(
                id: "msg-pat-2",
                account_id: workAccountID,
                thread_id: "thr-pat-rustconf",
                sender: "Pat Colleague",
                sender_detail: "pat@studio.example",
                subject: "RustConf 2026 invite",
                snippet: "I asked my manager and they will cover the ticket. Can you confirm by Friday?",
                date: now.addingTimeInterval(-7200),
                labels: [workLabel],
                unread: true,
                starred: false,
                has_attachments: true,
                message_count: 2,
                message_ids: ["msg-pat-1", "msg-pat-2"]
            ),
            MxrMessageRow(
                id: "msg-wendy-1",
                account_id: workAccountID,
                thread_id: "thr-wendy-api",
                sender: "Wendy Data",
                sender_detail: "wendy@platform.example",
                subject: "API design discussion for sync cursors",
                snippet: "Does boot_id plus sequence cover reconnect gaps without full snapshots?",
                date: now.addingTimeInterval(-86400),
                labels: [workLabel],
                unread: true,
                starred: true,
                has_attachments: false,
                message_count: 3,
                message_ids: ["msg-wendy-1"]
            ),
            MxrMessageRow(
                id: "msg-inv-2847",
                account_id: workAccountID,
                thread_id: "thr-inv-2847",
                sender: "Frank Billing",
                sender_detail: "billing@vendor.example",
                subject: "Invoice 2847 · $15,000 due",
                snippet: "Please remit payment for Q4 infrastructure services by Tuesday.",
                date: now.addingTimeInterval(-172800),
                labels: [workLabel, receiptsLabel],
                unread: false,
                starred: false,
                has_attachments: true,
                message_count: 1,
                message_ids: ["msg-inv-2847"]
            ),
            MxrMessageRow(
                id: "msg-maya-1",
                account_id: personalAccountID,
                thread_id: "thr-maya-visit",
                sender: "Maya Ortiz",
                sender_detail: "maya@family.example",
                subject: "Saturday arrival details",
                snippet: "Flight lands at 15:20 at Heathrow T5. See you Saturday.",
                date: now.addingTimeInterval(-259200),
                labels: [familyLabel],
                unread: false,
                starred: true,
                has_attachments: false,
                message_count: 4,
                message_ids: ["msg-maya-1"]
            )
        ]
    }

    static func sentRows() -> [MxrMessageRow] {
        let now = Date()
        return [
            MxrMessageRow(
                id: "msg-sent-pat",
                account_id: workAccountID,
                thread_id: "thr-pat-rustconf",
                sender: "You",
                subject: "Re: RustConf 2026 invite",
                snippet: "Thanks Pat. I will check the dates and confirm by Thursday.",
                date: now.addingTimeInterval(-10800),
                to: [MxrAddress(name: "Pat Colleague", email: "pat@studio.example")],
                labels: [workLabel],
                message_count: 2,
                message_ids: ["msg-sent-pat"]
            ),
            MxrMessageRow(
                id: "msg-sent-wendy",
                account_id: workAccountID,
                thread_id: "thr-wendy-api",
                sender: "You",
                subject: "Re: API design discussion for sync cursors",
                snippet: "I think boot_id covers it. Let us keep pages at 256 events and test a restart.",
                date: now.addingTimeInterval(-79200),
                to: [MxrAddress(name: "Wendy Data", email: "wendy@platform.example")],
                labels: [workLabel],
                message_count: 3,
                message_ids: ["msg-sent-wendy"]
            ),
            MxrMessageRow(
                id: "msg-sent-maya",
                account_id: personalAccountID,
                thread_id: "thr-maya-visit",
                sender: "You",
                subject: "Re: Saturday arrival details",
                snippet: "Perfect. I will meet you at arrivals in T5.",
                date: now.addingTimeInterval(-252000),
                to: [MxrAddress(name: "Maya Ortiz", email: "maya@family.example")],
                labels: [familyLabel],
                message_count: 4,
                message_ids: ["msg-sent-maya"]
            )
        ]
    }

    static func trashRows() -> [MxrMessageRow] {
        let now = Date()
        return [
            MxrMessageRow(
                id: "msg-trash-sam",
                account_id: personalAccountID,
                thread_id: "thr-trash-lunch",
                sender: "Sam Rivera",
                sender_detail: "sam@friends.example",
                subject: "Lunch moved to next week",
                snippet: "Sorry, something came up. Can we do next Thursday instead?",
                date: now.addingTimeInterval(-345600),
                message_count: 1,
                message_ids: ["msg-trash-sam"]
            ),
            MxrMessageRow(
                id: "msg-trash-webinar",
                account_id: workAccountID,
                thread_id: "thr-trash-webinar",
                sender: "Cloudline Events",
                sender_detail: "events@cloudline.example",
                subject: "Last seats: scaling Postgres webinar",
                snippet: "Join a live session on read replicas, pooling and slow queries.",
                date: now.addingTimeInterval(-518400),
                message_count: 1,
                message_ids: ["msg-trash-webinar"]
            )
        ]
    }

    static func spamRows() -> [MxrMessageRow] {
        let now = Date()
        return [
            MxrMessageRow(
                id: "msg-spam-prize",
                account_id: personalAccountID,
                thread_id: "thr-spam-prize",
                sender: "Rewards Desk",
                sender_detail: "winner@prize-alerts.example",
                subject: "You were picked for a $500 gift card",
                snippet: "Claim it within 24 hours. No purchase needed.",
                date: now.addingTimeInterval(-50400),
                unread: true,
                message_count: 1,
                message_ids: ["msg-spam-prize"]
            ),
            MxrMessageRow(
                id: "msg-spam-verify",
                account_id: workAccountID,
                thread_id: "thr-spam-verify",
                sender: "Account Services",
                sender_detail: "no-reply@secure-verify.example",
                subject: "Action needed: confirm your mailbox",
                snippet: "Your mailbox closes today unless you confirm your details.",
                date: now.addingTimeInterval(-136800),
                unread: true,
                message_count: 1,
                message_ids: ["msg-spam-verify"]
            )
        ]
    }

    static func rows(lensKind: String, labelID: String?, savedQuery: String?) -> [MxrMessageRow] {
        let inbox = inboxRows()
        let allMail = inbox + sentRows()
        switch (lensKind, labelID) {
        case ("inbox", _):
            return inbox
        case ("all_mail", _):
            return allMail
        case ("starred", _):
            return allMail.filter(\.starred)
        case ("sent", _), (_, .some("lbl-sent")):
            return sentRows()
        case ("trash", _), (_, .some("lbl-trash")):
            return trashRows()
        case ("spam", _), (_, .some("lbl-spam")):
            return spamRows()
        case ("label", .some(let id)):
            return allMail.filter { $0.labels.contains { $0.id == id } }
        case ("category", .some(let id)):
            return inbox.filter { categoryByThread[$0.thread_id] == id }
        case ("saved_search", _):
            return savedQuery.map { query in allMail.filter { matches($0, query: query) } } ?? []
        default:
            return []
        }
    }

    static func threads(_ rows: [MxrMessageRow]) -> [MxrMessageRow] {
        var seen = Set<String>()
        return rows.sorted { $0.date > $1.date }.filter { seen.insert($0.thread_id).inserted }
    }

    static func sidebar() -> MxrSidebarPayload {
        func item(_ id: String, _ label: String, _ lens: MxrSidebarLens, color: String? = nil) -> MxrSidebarItem {
            let found = threads(rows(lensKind: lens.kind, labelID: lens.labelId ?? lens.categoryId, savedQuery: nil))
            return MxrSidebarItem(
                id: id,
                label: label,
                unread: UInt32(found.filter(\.unread).count),
                total: UInt32(found.count),
                lens: lens,
                color: color
            )
        }
        return MxrSidebarPayload(sections: [
            MxrSidebarSection(id: "system", title: "System", items: [
                item("inbox", "Inbox", MxrSidebarLens(kind: "inbox")),
                item("starred", "Starred", MxrSidebarLens(kind: "starred")),
                item("sent", "Sent", MxrSidebarLens(kind: "label", labelId: "lbl-sent")),
                MxrSidebarItem(id: "drafts", label: "Drafts", total: UInt32(drafts().count), lens: MxrSidebarLens(kind: "label", labelId: "lbl-drafts")),
                item("spam", "Spam", MxrSidebarLens(kind: "label", labelId: "lbl-spam")),
                item("trash", "Trash", MxrSidebarLens(kind: "label", labelId: "lbl-trash")),
                item("all-mail", "All Mail", MxrSidebarLens(kind: "all_mail"))
            ]),
            MxrSidebarSection(id: "labels", title: "Labels", items: [familyLabel, workLabel, receiptsLabel].map { label in
                item(label.id, label.name, MxrSidebarLens(kind: "label", labelId: label.id), color: label.color)
            }),
            MxrSidebarSection(id: "categories", title: "Categories", items: [
                item("cat-travel", "Travel", MxrSidebarLens(kind: "category", categoryId: "cat-travel")),
                item("cat-money", "Money", MxrSidebarLens(kind: "category", categoryId: "cat-money"))
            ])
        ])
    }

    public static func mailboxInbox() -> MxrMailboxResponse {
        mailbox(lensKind: "inbox", labelID: nil, savedQuery: nil)
    }

    public static func mailbox(lensKind: String, labelID: String?, savedQuery: String?, accountID: String? = nil) -> MxrMailboxResponse {
        let found = threads(rows(lensKind: lensKind, labelID: labelID, savedQuery: savedQuery)
            .filter { accountID == nil || $0.account_id == accountID })
        let nav = sidebar()
        let title = nav.sections.flatMap(\.items).first { item in
            if let labelID { return item.lens.labelId == labelID || item.lens.categoryId == labelID }
            return item.lens.kind == lensKind
        }?.label
        return MxrMailboxResponse(
            sidebar: nav,
            mailbox: MxrMailboxPage(
                lensLabel: title ?? labelID ?? lensKind,
                view: "threads",
                counts: MxrMailboxCounts(unread: UInt64(found.filter(\.unread).count), total: UInt64(found.count)),
                has_more: false,
                groups: found.isEmpty ? [] : [MxrMessageGroup(id: "recent", label: "Recent", rows: found)]
            )
        )
    }

    static func matches(_ row: MxrMessageRow, query: String) -> Bool {
        query.split(separator: " ").allSatisfy { token in
            let parts = token.split(separator: ":", maxSplits: 1).map { $0.lowercased() }
            if parts.count == 2 {
                switch parts[0] {
                case "from":
                    return row.sender.lowercased().contains(parts[1]) || (row.sender_detail ?? "").lowercased().contains(parts[1])
                case "subject":
                    return row.subject.lowercased().contains(parts[1])
                case "has":
                    return parts[1] != "attachment" || row.has_attachments
                default:
                    return true
                }
            }
            let word = token.lowercased()
            return [row.sender, row.subject, row.snippet].contains { $0.lowercased().contains(word) }
        }
    }

    static func singleMessageThread(_ threadID: String) -> MxrThreadResponse? {
        let detailed: Set<String> = ["thr-pat-rustconf", "thr-wendy-api", "thr-inv-2847"]
        guard !detailed.contains(threadID),
              let row = (inboxRows() + trashRows() + spamRows() + snoozedRows()).first(where: { $0.thread_id == threadID }) else { return nil }
        let message = MxrMessageRow(
            id: row.id,
            account_id: row.account_id,
            thread_id: threadID,
            sender: row.sender,
            sender_detail: row.sender_detail,
            subject: row.subject,
            snippet: row.snippet,
            date: row.date,
            to: [MxrAddress(name: "BK", email: "bk@studio.example")],
            labels: row.labels,
            unread: row.unread,
            starred: row.starred
        )
        return MxrThreadResponse(
            thread: MxrThreadInfo(id: threadID, account_id: row.account_id, subject: row.subject),
            messages: [message],
            bodies: [MxrMessageBody(message_id: row.id, text_plain: row.snippet, text_html: nil)]
        )
    }

    public static func thread(for threadID: String) -> MxrThreadResponse {
        if let single = singleMessageThread(threadID) { return single }
        let now = Date()
        let subject: String
        let sender: String
        let email: String
        let html: String
        let plain: String
        switch threadID {
        case "thr-inv-2847":
            subject = "Invoice 2847 · $15,000 due"
            sender = "Frank Billing"
            email = "billing@vendor.example"
            plain = "Hello BK,\n\nAttached is Invoice 2847 for Q4 infrastructure services totalling $15,000.00. Please confirm once payment is scheduled.\n\nRegards,\nFrank"
            html = """
            <table width="600" bgcolor="#ffffff" cellpadding="20" style="border:1px solid #ddd;">
              <tr><td>
                <h2 style="margin-top:0;color:#10263b;">Invoice #2847</h2>
                <p>Hello BK,</p>
                <p>Attached is Invoice 2847 for Q4 infrastructure services totalling <strong>$15,000.00</strong>.</p>
                <img src="https://track.vendor.example/pixel.gif" width="1" height="1" />
                <p>Please confirm once payment is scheduled.</p>
              </td></tr>
            </table>
            """
        case "thr-wendy-api":
            subject = "API design discussion for sync cursors"
            sender = "Wendy Data"
            email = "wendy@platform.example"
            plain = "Hi BK,\n\nDoes boot_id plus sequence cover reconnect gaps without full snapshots? If the daemon restarts we get a fresh boot_id and signal reset cleanly.\n\nLet me know if you want to keep /api/v1/changes bounded at 256 events per page.\n\nWendy"
            html = "<p>Hi BK,</p><p>Does <code>boot_id</code> plus sequence cover reconnect gaps without full snapshots? If the daemon restarts we get a fresh <code>boot_id</code> and signal reset cleanly.</p><p>Let me know if you want to keep <code>/api/v1/changes</code> bounded at 256 events per page.</p><p>Wendy</p>"
        default:
            subject = "RustConf 2026 invite"
            sender = "Pat Colleague"
            email = "pat@studio.example"
            plain = "Hi BK,\n\nI asked my manager and they will cover the ticket and hotel. Can you confirm by Friday so I can book your pass?\n\nPat"
            html = "<p>Hi BK,</p><p>I asked my manager and they will cover the ticket and hotel. Can you confirm by Friday so I can book your pass?</p><div class=\"gmail_quote\">On Mon, Pat wrote: Let me check the conference budget first.</div><p>Pat</p>"
        }

        let m1 = MxrMessageRow(
            id: "msg-1-\(threadID)",
            account_id: workAccountID,
            thread_id: threadID,
            sender: sender,
            sender_detail: email,
            subject: subject,
            snippet: "Quick check before we finalize dates.",
            date: now.addingTimeInterval(-86400),
            to: [MxrAddress(name: "BK", email: "bk@studio.example")],
            unread: false,
            starred: false,
            has_attachments: false
        )
        let m2 = MxrMessageRow(
            id: "msg-2-\(threadID)",
            account_id: workAccountID,
            thread_id: threadID,
            sender: sender,
            sender_detail: email,
            subject: subject,
            snippet: String(plain.prefix(90)),
            date: now.addingTimeInterval(-7200),
            to: [MxrAddress(name: "BK", email: "bk@studio.example")],
            unread: true,
            starred: false,
            has_attachments: true
        )
        return MxrThreadResponse(
            thread: MxrThreadInfo(id: threadID, account_id: workAccountID, subject: subject),
            messages: [m1, m2],
            bodies: [
                MxrMessageBody(message_id: m1.id, text_plain: "Quick check before we finalize dates for this quarter.", text_html: nil),
                MxrMessageBody(
                    message_id: m2.id,
                    text_plain: plain,
                    text_html: html,
                    attachments: [
                        MxrAttachmentMeta(id: "att-1", filename: "schedule-2026.pdf", mime_type: "application/pdf", size_bytes: 86016)
                    ]
                )
            ],
            summary: MxrThreadSummary(
                summary: "\(sender) is waiting on your confirmation before Friday.",
                gist: nil,
                text: nil,
                model: "local",
                provenance: "local"
            )
        )
    }

    public static func snoozePresets(now: Date = Date(), calendar: Calendar = .current) -> [MxrSnoozePreset] {
        let today = calendar.startOfDay(for: now)
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: today) ?? now
        func at(_ hour: Int, on day: Date) -> Date? {
            calendar.date(bySettingHour: hour, minute: 0, second: 0, of: day)
        }
        func next(weekday: Int, hour: Int) -> Date? {
            calendar.nextDate(after: tomorrow, matching: DateComponents(hour: hour, minute: 0, weekday: weekday), matchingPolicy: .nextTime)
        }
        let candidates: [(String, String, String, Date?)] = [
            ("later_today", "Later today", "18:00", at(18, on: today)),
            ("tonight", "Tonight", "21:00", at(21, on: today)),
            ("tomorrow", "Tomorrow morning", "08:00", at(8, on: tomorrow)),
            ("weekend", "Weekend", "Sat 09:00", next(weekday: 7, hour: 9)),
            ("next_week", "Next Monday", "Mon 08:00", next(weekday: 2, hour: 8))
        ]
        return candidates.compactMap { id, name, label, wakeAt in
            guard let wakeAt, wakeAt > now else { return nil }
            return MxrSnoozePreset(id: id, name: name, label: label, wakeAt: wakeAt)
        }
    }
}
