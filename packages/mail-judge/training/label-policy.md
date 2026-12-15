# What the right answer is

A mail client sorts each inbound email into one home. The owner is Alex (alex@demo.mxr.local, work address alex@work.demo.mxr.local). Judge what a careful Alex would want, never what headers suggest.

| home | holds | who |
|---|---|---|
| messages | A human being wrote this to Alex, or to a small group Alex is part of. The tool that carried it does not matter: a support agent's own reply through a ticket system, a dentist's receptionist writing by hand, a landlord, a recruiter's note that is specific to Alex, a small-business owner's personal reply from info@. | person |
| updates | A system tells Alex something about Alex's own account, order, booking, money, project, device or calendar, whoever's name is on it. Receipts, invoices sent by a billing system, codes, security alerts, shipping, statements, reminders, CI, GitHub, Jira and document-share notices, calendar invitations and responses, out-of-office auto-replies, terms and policy notices, sign-up confirmations, surveys about a specific purchase. | machine |
| reading | Content or promotion sent to many: newsletters, digests of posts, marketing, offers, product announcements, event promotion, public mailing-list discussion. | list |

Fixed rulings:
1. Alex only in Cc on a thread Alex never wrote in, from a person, with no request to Alex: who person, home updates. The same for one person writing to more than ten recipients with no request to Alex by name.
2. Public or open mailing-list posts (open-source lists, community groups): who list, home reading. A colleague writing to a small team alias that adds List-Id: who person, home messages.
3. Marketing from a company Alex buys from is reading, even when the same address also sends receipts. A receipt with some promotion in it is updates.
4. "Your trial ends", "payment failed", "price change on your plan", "cart reserved until" : the first three are updates, an abandoned-cart nudge is reading.
5. Cold sales outreach in a person's name: who person, home messages, also_ok [reading, updates]. A recruiter's specific note: messages. A mass recruiter job blast or job-alert digest: reading.
6. A social network's "X sent you a message" or "X commented": updates. Its "people you may know" or weekly digest: reading.
7. Phishing that copies a company notice: who machine, home updates, also_ok [reading]; landing in messages is an error. A scam in a stranger's name ("I have a proposal"): who person, home messages, also_ok [updates, reading].
8. A mass notice from an institution Alex belongs to (school, council, employer HR, residents' association) is updates when it affects Alex (closure, deadline, policy), reading when it is a general newsletter.
9. A forwarded newsletter or receipt with a human's note, or a bare forward from a friend: messages.
10. Community digest (many posts in one): reading. A direct reply to Alex's own post: updates.

`also_ok` lists other homes a reasonable owner would also accept. Use it only for real ambiguity, on at most 12% of emails outside rulings 5 and 7.
`critical` is true when burying the email would cost Alex something: security, codes, failed payment, bill due, medical, legal, travel change, school or work deadline.

# Todos and Records

Two more questions, apart from the home and from each other. Each answer is `yes`, `no` or `maybe`. A `maybe` does not count in the fit or in a score.

**`todo`: on the day it arrived, did this email leave Alex with something to do?**

- Yes: a bill to pay by hand, a failed payment, a document to sign, a form to fill in, a deadline to meet, a direct question or request from a person that needs an answer, an appointment to confirm, an item to return or collect, a subscription to renew or cancel by a date, an account check that Alex has to finish.
- No: offers, "complete your profile", "leave a review", one-time codes and sign-in links, receipts, shipping news, "payment taken automatically", "no action needed", a request to somebody else or to everyone, a courtesy question that nobody waits on.
- Maybe: a sign-up confirmation when the account does not work without it.

**`record`: will Alex want to find this again in months or years?**

- Yes: receipts, invoices, order confirmations, refunds, contracts, leases, signed or final documents, policies, warranties, licence keys, bookings and tickets with a reference, statements, payslips, tax documents, certificates, results, government letters, and a person's email that holds a document or lasting facts.
- No: codes, security alerts, marketing, newsletters, social and project notifications, "out for delivery" and "delivered", reminders for something already booked, arrangements that end with the day.
- Maybe: "your statement is ready" with no figures in it, a change of terms, a welcome email with account details, a small routine payment alert.
