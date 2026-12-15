"""Fit the weights that sort mail into Messages, Notices, Newsletters, Todos and Records.

Run from the repository root:

    uv run --with numpy --with scipy python training/fit.py cross-validate
    uv run --with numpy --with scipy python training/fit.py write

Add the path of an .npz file to `write` to learn from more emails than the
invented ones. See README.md next to this file.
"""

import hashlib
import json
import os
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
import scipy.sparse as sparse
from scipy.optimize import minimize

HERE = Path(__file__).resolve().parent
JUDGE = HERE.parent / "src"
EMAILS = HERE / "emails"
HOMES = ["messages", "updates", "reading"]
USES = ["todo", "record"]
PILES = len(HOMES) + len(USES)
ANSWERS = {"yes": 1, "no": 0, "maybe": -1, "": -1}
WHO = {"person": 0, "machine": 1, "list": 2}
COST = np.array([[0, 6, 10], [2, 0, 4], [2, 1, 0]], float)
SURE = 0.8
BUCKETS = 1 << 17
WORD_SCALE = 4.0
SIGN_PULL = 0.2
WORD_PULL = 0.03
BIAS_PULL = 0.5
HOLDS = 0.4
INVENTED_USE_WEIGHT = 0.4
MUTATION_WEIGHTS = {
    "none": 1.0,
    "no-list-headers": 0.4,
    "headers-only": 0.6,
    "all-attacks": 0.4,
}
SENT_WITH = {
    "person": {
        "no_reply": 0.0,
        "hidden_to": 0.03,
        "unsubscribe": 0.03,
        "one_click": 0.0,
        "list_id": 0.02,
        "bulk": 0.0,
        "campaign": 0.0,
        "links": 0.05,
        "templated": 0.0,
    },
    "machine": {
        "no_reply": 0.4,
        "hidden_to": 0.13,
        "unsubscribe": 0.06,
        "one_click": 0.1,
        "list_id": 0.08,
        "bulk": 0.03,
        "campaign": 0.02,
        "links": 0.34,
        "templated": 0.45,
    },
    "list": {
        "no_reply": 0.08,
        "hidden_to": 0.12,
        "unsubscribe": 0.4,
        "one_click": 0.8,
        "list_id": 0.13,
        "bulk": 0.2,
        "campaign": 0.2,
        "links": 0.75,
        "templated": 0.13,
    },
}
TEXT_MUTATIONS = ["none", "all-attacks"]
TEST = "handler::tests::mode_bench::grade_a_benchmark_file"


def sign_names():
    judge = (JUDGE / "signs.rs").read_text()
    cues = (JUDGE / "cues.rs").read_text()
    fixed = re.findall(r'^    (\w+) => "', judge[judge.index("\nsigns! {") :], re.M)
    listed = cues[cues.index("const ALL") : cues.index("const fn reason")]
    cue = re.findall(r"^        Self::(\w+),$", listed, re.M)
    return fixed + ["Subject" + name for name in cue] + ["Opening" + name for name in cue]


def starting_weights(names):
    table = json.loads((HERE / "starting-weights.json").read_text())
    unknown = set(table) - set(names)
    if unknown:
        raise SystemExit(f"starting-weights.json names signs the judge does not have: {sorted(unknown)}")
    start = np.array([table.get(name, [0, 0, 0]) for name in names], float) * 0.8
    return start - start.mean(1, keepdims=True)


def text_as_email(row):
    number = int(hashlib.md5(row["id"].encode()).hexdigest(), 16)
    chance = random.Random(number)
    who = row["who"]
    sent = SENT_WITH[who]
    happens = {name: chance.random() < share for name, share in sent.items()}
    sender = row["from"]
    if happens["no_reply"] and "@" in sender:
        sender = re.sub(r"[^\s<@]+@", "no-reply@", sender)
    domain = sender.rsplit("@", 1)[-1].strip("> ") if "@" in sender else "x.example"
    token = f"{number % 10**12:x}"
    from_phone = who == "person" and number % 3 == 0
    headers = [
        ["From", sender],
        ["To", "undisclosed-recipients:;" if happens["hidden_to"] else "Alex Demo <alex@demo.mxr.local>"],
        ["Subject", row["subject"]],
        ["Date", "Tue, 24 Nov 2026 09:12:44 +0000"],
        ["Message-ID", f"<CA{token}@mail.gmail.com>" if from_phone else f"<{token}@{domain}>"],
    ]
    if happens["unsubscribe"] or happens["one_click"]:
        headers.append(["List-Unsubscribe", f"<https://{domain}/u/{token}>"])
    if happens["one_click"]:
        headers.append(["List-Unsubscribe-Post", "List-Unsubscribe=One-Click"])
    if happens["list_id"]:
        headers.append(["List-Id", f"<{token}.{domain}>"])
    if happens["bulk"]:
        headers.append(["Precedence", "bulk"])
    if happens["campaign"]:
        headers.append(["X-Campaign-Id", token])
    if who != "person" and number % 2:
        headers.append(["Feedback-ID", f"{number % 997}:{domain}:AmazonSES"])
    text = row["text"]
    if happens["links"]:
        text += "".join(f"\n\nhttps://{domain}/{token}{part}" for part in range(chance.randint(3, 9)))
    return {
        "id": row["id"],
        "family": "text",
        "lang": row.get("lang", ""),
        "headers": headers,
        "text": text,
        "html": None,
        "context": {"sender_subjects": [row["subject"]] * 12 if happens["templated"] else []},
        "expect": {"who": who, "home": HOMES[WHO[who]], "why": "", **{use: row[use] for use in USES}},
    }


def test_binary():
    cmd = [
        "cargo",
        "test",
        "--config",
        f"patch.crates-io.mail-judge.path={json.dumps(str(HERE.parent))}",
    ]
    for crate, env in (
        ("mail-signs", "MAIL_SIGNS_PATH"),
        ("mail-codes", "MAIL_CODES_PATH"),
        ("mail-parcels", "MAIL_PARCELS_PATH"),
    ):
        if path := os.environ.get(env):
            cmd += ["--config", f"patch.crates-io.{crate}.path={json.dumps(path)}"]
    built = subprocess.run(
        cmd + ["-p", "mxr", "--lib", "--no-run", "--message-format=json"],
        cwd=os.environ["MXR_SOURCE"],
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout
    for line in reversed(built.splitlines()):
        if line.startswith("{") and (path := json.loads(line).get("executable")):
            return path
    raise SystemExit("cargo named no test binary")


def observe(binary, source, mutations, out):
    subprocess.run(
        [binary, "--ignored", "--exact", TEST],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=os.environ
        | {
            "MXR_MODE_BENCH": str(source),
            "MXR_MODE_BENCH_MUTATIONS": ",".join(mutations),
            "MXR_MODE_BENCH_OUT": str(out),
            "RUST_MIN_STACK": "16777216",
        },
    )
    return {mutation: Path(f"{out}.{mutation}.jsonl") for mutation in mutations}


def collect(names, into):
    binary = os.environ.get("MXR_TEST_BINARY") or test_binary()
    sets = {}
    for path in sorted(EMAILS.glob("full/*.jsonl")):
        found = observe(binary, path, MUTATION_WEIGHTS, into / path.stem)
        sets[path.stem] = [read(names, f, MUTATION_WEIGHTS[m]) for m, f in found.items()]
    for path in sorted(EMAILS.glob("text/*.jsonl")):
        rows = [text_as_email(json.loads(line)) for line in path.read_text().splitlines()]
        source = into / f"{path.stem}.emails"
        source.write_text("\n".join(json.dumps(row, ensure_ascii=False) for row in rows))
        found = observe(binary, source, TEXT_MUTATIONS, into / path.stem)
        sets[path.stem] = [read(names, f, MUTATION_WEIGHTS[m]) for m, f in found.items()]
    return sets


class Emails:
    def __init__(self, signs, words, answers, weights, also_ok, uses, use_weights):
        self.signs = signs
        self.words = words
        self.answers = answers
        self.weights = weights
        self.also_ok = also_ok
        self.uses = uses
        self.use_weights = use_weights

    @staticmethod
    def joined(parts):
        return Emails(
            np.concatenate([part.signs for part in parts]),
            sparse.vstack([part.words for part in parts]).tocsr(),
            np.concatenate([part.answers for part in parts]),
            np.concatenate([part.weights for part in parts]),
            [ok for part in parts for ok in part.also_ok],
            np.concatenate([part.uses for part in parts]),
            np.concatenate([part.use_weights for part in parts]),
        )


def read(names, path, weight):
    position = {name: index for index, name in enumerate(names)}
    signs, answers, weights, also_ok, uses = [], [], [], [], []
    columns, values, starts = [], [], [0]
    for line in path.read_text().splitlines():
        row = json.loads(line)
        if row["who"] == "missing" or row["rule"] in ("delivery", "invite"):
            continue
        seen = np.zeros(len(names))
        for name, count in row["signs"].items():
            seen[position[name]] = count
        signs.append(seen)
        answers.append(WHO[row["expected_who"]])
        weights.append(weight * (0.4 if row["also_ok"] else 1.0))
        also_ok.append({HOMES.index(home) for home in row["also_ok"]})
        uses.append([ANSWERS[row[use]] for use in USES])
        words = {}
        for part in row["words"]:
            buckets = sorted({bucket % BUCKETS for bucket in part})
            for bucket in buckets:
                words[bucket] = words.get(bucket, 0) + 1 / np.sqrt(len(buckets))
        columns += words.keys()
        values += words.values()
        starts.append(len(columns))
    return Emails(
        np.array(signs),
        sparse.csr_matrix((values, columns, starts), shape=(len(signs), BUCKETS)),
        np.array(answers),
        np.array(weights),
        also_ok,
        np.array(uses),
        np.full(len(signs), weight * INVENTED_USE_WEIGHT),
    )


def barred_from_messages(names, signs):
    has = lambda name: signs[:, names.index(name)] > 0
    hard_commercial = (
        has("SaysAutomatic")
        | has("OpeningOffer")
        | has("OpeningBasket")
        | has("OpeningIssue")
        | has("OpeningCode")
        | has("OpeningSecurity")
        | has("OpeningAwayReply")
        | has("OpeningCalendarReply")
        | has("SubjectCode")
        | has("SubjectSecurity")
        | has("SubjectOffer")
        | has("SubjectBasket")
        | has("SubjectIssue")
        | has("SubjectAwayReply")
        | has("SubjectCalendarReply")
        | has("BillingDocument")
        | has("BankAlert")
    )
    by_hand = (
        ~has("HeaderConflict")
        & ~hard_commercial
        & ~has("FieldList")
        & ~has("StatesTotal")
        & ~has("HtmlUnsubscribe")
        & has("OpeningFirstPerson")
        & (has("OpeningQuestion") | has("OpeningFamiliar") | has("Signed"))
    )
    trusted_reply = has("AnswersOwner")
    carried = trusted_reply | (
        by_hand
        & (
            has("OpeningRelayed")
            | has("Signed")
            | (~has("Unsubscribe") & ~has("Campaign") & ~has("Bulk") & ~has("OneClick"))
        )
    )
    friend = has("FreeMail") & (has("WrittenTo") | trusted_reply)
    listed = has("ListId") & ~friend
    same_org = has("SameOrganisation")
    offered_exit = (
        has("Unsubscribe")
        & ~same_org
        & ~trusted_reply
        & (has("HeaderConflict") | hard_commercial | (~has("Signed") & ~by_hand))
    )
    machine = (
        has("Automatic")
        | has("NoReply")
        | has("Notifier")
        | has("NotifyingAddress")
        | has("NotifyingDomain")
    )
    newsletter = has("NewsletterAddress") | has("NewsletterDomain") | has("Campaign")
    conflict = has("HeaderConflict") & ~same_org & ~trusted_reply
    return (
        has("AutoReply")
        | conflict
        | listed
        | (newsletter & ~same_org & ~trusted_reply)
        | offered_exit
        | (machine & ~carried)
    )


def solve(emails, start, outputs, missed):
    sign_count = emails.signs.shape[1]
    by_bucket = emails.words.T.tocsr()
    split_at = outputs * sign_count

    def split(flat):
        signs = flat[:split_at].reshape(sign_count, outputs)
        words = flat[split_at:-outputs].reshape(BUCKETS, outputs)
        return signs, words, flat[-outputs:]

    def loss(flat):
        signs, words, bias = split(flat)
        cost, slope = missed(emails.signs @ signs + emails.words @ words + bias)
        moved = signs - start
        pulled = SIGN_PULL * (moved**2).sum() + WORD_PULL * (words**2).sum()
        gradient = [
            (emails.signs.T @ slope + 2 * SIGN_PULL * moved).ravel(),
            (by_bucket @ slope + 2 * WORD_PULL * words).ravel(),
            slope.sum(0) + 2 * BIAS_PULL * bias,
        ]
        return cost + pulled + BIAS_PULL * (bias**2).sum(), np.concatenate(gradient)

    first = np.concatenate([start.ravel(), np.zeros(outputs * (BUCKETS + 1))])
    found = minimize(loss, first, jac=True, method="L-BFGS-B", options={"maxiter": 600})
    return split(found.x)


def fit_homes(names, start, emails):
    barred = barred_from_messages(names, emails.signs)
    weights = np.where(barred & (emails.answers == 0), 0, emails.weights)
    each = np.arange(len(weights))

    def missed(scores):
        scores[barred, 0] = -1e3
        scores -= scores.max(1, keepdims=True)
        odds = np.exp(scores)
        total = odds.sum(1, keepdims=True)
        cost = -((scores[each, emails.answers] - np.log(total[:, 0])) * weights).sum()
        slope = odds / total
        slope[each, emails.answers] -= 1
        return cost, slope * weights[:, None]

    return [part - part.mean(-1, keepdims=True) for part in solve(emails, start, len(HOMES), missed)]


def fit_uses(names, emails):
    holds = emails.uses > 0
    weights = np.where(emails.uses < 0, 0, emails.use_weights[:, None])

    def missed(scores):
        cost = (weights * np.logaddexp(0, np.where(holds, -scores, scores))).sum()
        return cost, weights * (1 / (1 + np.exp(-np.clip(scores, -50, 50))) - holds)

    return solve(emails, np.zeros((len(names), len(USES))), len(USES), missed)


def fit(names, start, emails):
    parts = zip(fit_homes(names, start, emails), fit_uses(names, emails))
    return tuple(np.concatenate(pair, -1) for pair in parts)


def rounded(fitted):
    signs, words, bias = fitted
    return (
        np.round(signs * 10).astype(int),
        np.clip(np.round(words * 10 / WORD_SCALE), -127, 127).astype(np.int8),
        np.round(bias * 10).astype(int),
    )


def counted(names, path):
    kept = np.load(path)
    if kept["names"].tolist() != names or kept["words_shape"][1] != BUCKETS:
        raise SystemExit(f"{path} was counted with other signs or another table size")
    words = sparse.csr_matrix(
        (kept["words_data"], kept["words_indices"], kept["words_indptr"]), shape=kept["words_shape"]
    )
    rows = len(kept["answers"])
    return Emails(
        kept["signs"].astype(float),
        words,
        kept["answers"],
        kept["weights"],
        [set()] * rows,
        kept["uses"],
        kept["use_weights"],
    )


def scored(weights, emails):
    signs, words, bias = weights
    return (emails.signs @ signs + emails.words @ (words * WORD_SCALE) + bias) / 10


def harmonic(found, expected, weights):
    both = (weights * (found & expected)).sum()
    return 2 * both / max(1e-9, (weights * found).sum() + (weights * expected).sum())


def grade(names, weights, emails):
    every = scored(weights, emails)
    scores = every[:, : len(HOMES)]
    scores[barred_from_messages(names, emails.signs), 0] = -1e9
    scores -= scores.max(1, keepdims=True)
    odds = np.exp(scores)
    odds /= odds.sum(1, keepdims=True)
    picks = (odds @ COST).argmin(1)
    pairs = zip(picks, emails.answers, emails.also_ok)
    right = np.array([pick == answer or pick in ok for pick, answer, ok in pairs])
    graded = np.where(right, emails.answers, picks)
    alike = np.ones(len(picks))
    homes = [harmonic(graded == home, emails.answers == home, alike) for home in range(3)]
    sure = odds[np.arange(len(picks)), picks] >= SURE
    held = every[:, len(HOMES) :] >= np.log(HOLDS / (1 - HOLDS))
    uses = "".join(
        f"  {use} F1 {harmonic(held[:, at], emails.uses[:, at] > 0, emails.uses[:, at] >= 0):.1%}"
        for at, use in enumerate(USES)
    )
    return f"home {right.mean():.1%}  macro-F1 {np.mean(homes):.1%}  sure {sure.mean():.1%}{uses}"


def write(weights):
    signs, words, bias = weights
    rows = "".join(f"    [{', '.join(map(str, row))}],\n" for row in signs)
    (JUDGE / "weights.rs").write_text(
        f"pub(crate) const BIAS: [i16; {PILES}] = [{', '.join(map(str, bias))}];\n\n"
        f"pub(crate) const WEIGHTS: &[[i16; {PILES}]] = &[\n{rows}];\n"
    )
    (JUDGE / "words.bin").write_bytes(words.tobytes())


def main():
    if sys.argv[1:2] not in (["cross-validate"], ["write"]) or len(sys.argv) > 3:
        raise SystemExit(__doc__)
    names = sign_names()
    start = starting_weights(names)
    with tempfile.TemporaryDirectory(prefix="mxr-mail-judge-") as folder:
        sets = collect(names, Path(folder))
    if sys.argv[1] == "cross-validate":
        for left_out in sorted(path.stem for path in EMAILS.glob("full/*.jsonl")):
            rest = [part for name, parts in sets.items() if name != left_out for part in parts]
            weights = rounded(fit(names, start, Emails.joined(rest)))
            print(left_out, grade(names, weights, sets[left_out][0]), flush=True)
        return
    emails = [part for parts in sets.values() for part in parts]
    emails += [counted(names, path) for path in sys.argv[2:]]
    weights = rounded(fit(names, start, Emails.joined(emails)))
    write(weights)
    for name, parts in sets.items():
        print(name, grade(names, weights, parts[0]))


if __name__ == "__main__":
    main()
