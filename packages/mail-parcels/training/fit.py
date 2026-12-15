"""Fit the weights that find the parcel in an email.

Run from the repository root:

    uv run --with numpy --with scipy python training/fit.py cross-validate
    uv run --with numpy --with scipy python training/fit.py write

See README.md next to this file.
"""

import collections
import hashlib
import json
import os
import random
import re
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
import scipy.sparse as sparse
from scipy.optimize import minimize

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SOURCE = HERE.parent / "src"
EMAILS = HERE / "emails"
BUCKETS = 1 << 15
SCALE = 40
SHOW = 0.7
KINDS = "pmrsn"
STAGES = [
    "ordered",
    "preparing",
    "moving",
    "today",
    "missed",
    "collect",
    "delivered",
    "problem",
    "back",
    "cancelled",
]
PULL_EMAIL = 0.3
PULL_NUMBER = 0.5
COPIES = 3
COPY_WEIGHT = 0.5
OTHER_KIND_WEIGHT = 0.5
FOLDS = 5
UPPER = "ABCDEFGHJKLMNPRSTUVWXYZ"
DIGITS = "0123456789"
COURIERS = ["Royal Mail", "Evri", "DPD", "UPS", "FedEx", "DHL", "Yodel"]


def some(chance, alphabet, count):
    return "".join(chance.choice(alphabet) for _ in range(count))


def digits(chance, *counts, between=""):
    return between.join(some(chance, DIGITS, count) for count in counts)


TRACKING = {
    "two letters, 9 digits, two letters": lambda c: (
        some(c, UPPER, 2) + digits(c, 9) + c.choice(["GB", "GB", "DE", "CN", "NL", "US", some(c, UPPER, 2)])
    ),
    "1 letter, 4 characters, 11 digits": lambda c: (
        c.choice("HTCMP") + digits(c, 4) + c.choice("ABC") + digits(c, 10)
    ),
    "14 digits": lambda c: digits(c, 14),
    "15 digits in groups": lambda c: digits(c, *c.choice([(4, 4, 4, 3), (4, 4, 3, 3)]), between=" "),
    "16 capitals and digits": lambda c: some(c, UPPER + DIGITS, 16),
    "12 digits": lambda c: digits(c, 12),
    "10 digits": lambda c: digits(c, 10),
    "22 digits in groups of 4": lambda c: "9400 " + digits(c, 4, 4, 4, 4, 2, between=" "),
    "18 characters starting 1Z": lambda c: "1Z" + some(c, UPPER + DIGITS, 6) + digits(c, 10),
    "two letters and 10 digits": lambda c: some(c, UPPER, 2) + digits(c, 10),
    "two letters and 16 digits": lambda c: some(c, UPPER, 2) + digits(c, 16),
    "8 digits": lambda c: digits(c, 8),
    "three letters and 12 digits": lambda c: some(c, UPPER, 3) + digits(c, 12),
    "two letters, groups of 4 digits, two letters": lambda c: (
        f"{some(c, UPPER, 2)} {digits(c, 4, 4, 1, between=' ')}{some(c, UPPER, 2)}"
    ),
}
ORDER = {
    "5 digits": lambda c: digits(c, 5),
    "6 digits": lambda c: digits(c, 6),
    "7 digits": lambda c: digits(c, 7),
    "8 digits": lambda c: digits(c, 8),
    "10 digits": lambda c: digits(c, 10),
    "3-7-7 digits with hyphens": lambda c: digits(c, 3, 7, 7, between="-"),
    "2-5-5 digits with hyphens": lambda c: digits(c, 2, 5, 5, between="-"),
    "letter and 10 digits": lambda c: some(c, UPPER, 1) + digits(c, 10),
    "letters, hyphen, 6 digits": lambda c: some(c, UPPER, c.choice([2, 3])) + "-" + digits(c, 6),
    "10 capitals and digits": lambda c: some(c, UPPER + DIGITS, 10),
    "# and 4 digits": lambda c: c.choice(["#", ""]) + c.choice(DIGITS[1:]) + digits(c, 3),
    "three letters and 8 digits": lambda c: some(c, UPPER, 3) + digits(c, 8),
    "year, hyphen, 6 digits": lambda c: c.choice(["2024", "2025", "2026"]) + "-" + digits(c, 6),
}


def filled(row, copy):
    """The email with made-up numbers in it, and those numbers. Copy 0 has the forms the author asked for."""
    chance = random.Random(f"{row['id']}/{copy}")
    numbers = {}
    for field, forms in (("tracking", TRACKING), ("order", ORDER)):
        if field in row:
            numbers[field] = forms[row[field] if copy == 0 else chance.choice(list(forms))](chance)

    def put(text):
        for field in ("tracking", "order"):
            text = text.replace("{{%s}}" % field.upper(), numbers.get(field, "")).replace("##", "#")
        return text

    sender = row.get("courier", "") if row.get("written_by") == "the courier" else ""
    if row.get("about", "").startswith("courier"):
        sender = chance.choice(COURIERS)
    return {"sender": sender, "subject": put(row["subject"]), "text": put(row["text"])}, numbers


def bare(number):
    return re.sub(r"[^0-9a-z]", "", (number or "").lower())


def reader():
    """Build the program that prints the signs of each email, and give its path."""
    cmd = [
        "cargo",
        "build",
        "--release",
        "-p",
        "mail-parcels",
        "--features",
        "training",
        "--example",
        "parcel_signs",
    ]
    if signs := os.environ.get("MAIL_SIGNS_PATH"):
        cmd += ["--config", f"patch.crates-io.mail-signs.path={json.dumps(signs)}"]
    built = subprocess.run(
        cmd + ["--message-format=json"],
        stdout=subprocess.PIPE,
        text=True,
        check=True,
        cwd=ROOT,
    ).stdout.splitlines()
    programs = [json.loads(line).get("executable") for line in built if line.startswith("{")]
    return next(path for path in reversed(programs) if path)


def table(rows):
    starts = np.cumsum([0] + [len(row) for row in rows])
    places = np.concatenate([np.array(row, np.int32) for row in rows]) if rows else []
    return sparse.csr_matrix((np.ones(starts[-1], np.float32), places, starts), shape=(len(rows), BUCKETS))


def is_same_time(value, words):
    """Whether the words that the author named hold this day, or the other way round."""
    value, words = " ".join(value.lower().split()), " ".join((words or "").lower().split())
    return bool(words) and (value in words or words in value)


class Values:
    """The numbers or the times of all emails, with their signs."""

    def __init__(self, shown):
        self.email = np.array([email for email, values in enumerate(shown) for _ in values])
        self.value = [value for values in shown for value, _ in values]
        self.signs = table([signs for values in shown for _, signs in values])


class Emails:
    """Every email with its signs and its right answers, and every number in it."""

    def __init__(self, rows):
        asked, self.row, self.copy, self.right = [], [], [], []
        for index, row in enumerate(rows):
            for copy in range(COPIES if "tracking" in row or "order" in row else 1):
                email, numbers = filled(row, copy)
                asked.append(json.dumps(email, ensure_ascii=False))
                self.row.append(index)
                self.copy.append(copy)
                self.right.append(numbers)
        shown = subprocess.run(
            [reader()], input="\n".join(asked), stdout=subprocess.PIPE, text=True, check=True
        ).stdout.splitlines()
        shown = [json.loads(line) for line in shown]
        self.signs = table([signs for signs, _, _ in shown])
        self.numbers = Values([numbers for _, numbers, _ in shown])
        self.times = Values([times for _, _, times in shown])
        self.row, self.copy = np.array(self.row), np.array(self.copy)
        self.kind = np.array([KINDS.index(rows[row]["kind"]) for row in self.row])
        self.stage = np.array(
            [STAGES.index(rows[row]["stage"]) if rows[row].get("stage") else -1 for row in self.row]
        )
        self.words = [(rows[row].get("when"), rows[row].get("slot")) for row in self.row]

    def is_number(self, field):
        return np.array(
            [
                bare(value) == bare(self.right[email].get(field))
                for email, value in zip(self.numbers.email, self.numbers.value)
            ]
        )

    def is_time(self):
        return np.array(
            [
                any(is_same_time(value, words) for words in self.words[email])
                for email, value in zip(self.times.email, self.times.value)
            ]
        )


def descend(loss, size):
    return minimize(loss, np.zeros(size), jac=True, method="L-BFGS-B", options={"maxiter": 400}).x


def fit_choice(signs, answers, weights, choices):
    by_sign, everyone = signs.T.tocsr(), np.arange(len(answers))

    def loss(flat):
        table, bias = flat[:-choices].reshape(BUCKETS, choices), flat[-choices:]
        scores = signs @ table + bias
        scores -= scores.max(1, keepdims=True)
        odds = np.exp(scores)
        total = odds.sum(1, keepdims=True)
        cost = (weights * (np.log(total[:, 0]) - scores[everyone, answers])).sum()
        slope = odds / total
        slope[everyone, answers] -= 1
        slope *= weights[:, None]
        gradient = np.concatenate([(by_sign @ slope + 2 * PULL_EMAIL * table).ravel(), slope.sum(0)])
        return cost + PULL_EMAIL * (table**2).sum(), gradient

    flat = descend(loss, (BUCKETS + 1) * choices)
    return flat[:-choices].reshape(BUCKETS, choices), flat[-choices:]


def fit_yes(signs, answers, weights):
    by_sign = signs.T.tocsr()

    def loss(flat):
        scores = signs @ flat[:-1] + flat[-1]
        cost = (weights * np.logaddexp(0, np.where(answers, -scores, scores))).sum()
        slope = weights * (1 / (1 + np.exp(-np.clip(scores, -50, 50))) - answers)
        gradient = np.append(by_sign @ slope + 2 * PULL_NUMBER * flat[:-1], slope.sum())
        return cost + PULL_NUMBER * (flat[:-1] ** 2).sum(), gradient

    flat = descend(loss, BUCKETS + 1)
    return flat[:-1], flat[-1]


def whole(table, bias):
    return np.clip(np.round(table * SCALE), -127, 127), np.round(bias * SCALE).astype(int)


def fit(emails, use):
    chosen = np.flatnonzero(use & (emails.copy == 0))
    kinds = whole(*fit_choice(emails.signs[chosen], emails.kind[chosen], np.ones(len(chosen)), len(KINDS)))
    chosen = chosen[emails.stage[chosen] >= 0]
    weights = np.where(emails.kind[chosen] == 0, 1, OTHER_KIND_WEIGHT)
    stages = whole(*fit_choice(emails.signs[chosen], emails.stage[chosen], weights, len(STAGES)))
    email = emails.numbers.email
    chosen = np.flatnonzero(use[email])
    weights = np.where(emails.copy[email[chosen]] == 0, 1, COPY_WEIGHT)
    numbers = [
        fit_yes(emails.numbers.signs[chosen], emails.is_number(field)[chosen], weights)
        for field in ("tracking", "order")
    ]
    numbers = whole(np.stack([table for table, _ in numbers], 1), np.array([bias for _, bias in numbers]))
    email = emails.times.email
    chosen = np.flatnonzero((use & (emails.copy == 0))[email])
    table, bias = fit_yes(emails.times.signs[chosen], emails.is_time()[chosen], np.ones(len(chosen)))
    return kinds, stages, numbers, whole(table[:, None], np.array([bias]))


def grade(emails, scores, which):
    kinds, stages, numbers, times = scores
    raised = np.exp(kinds - kinds.max(1, keepdims=True))
    parcel = raised[:, 0] / raised.sum(1) >= SHOW
    asked, right = collections.Counter(), collections.Counter()

    def count(name, is_right):
        asked[name] += 1
        right[name] += bool(is_right)

    found = [{}, {}]
    for row, email in enumerate(emails.numbers.email):
        for field in (0, 1):
            score = numbers[row, field]
            if score >= 0 and score > found[field].get(email, (-1, ""))[0]:
                found[field][email] = (score, emails.numbers.value[row])
    best, is_time = {}, emails.is_time()
    for row, email in enumerate(emails.times.email):
        if times[row, 0] >= 0 and times[row, 0] > best.get(email, (-1, False))[0]:
            best[email] = (times[row, 0], is_time[row])
    for email in which:
        is_parcel = emails.kind[email] == 0
        if is_parcel:
            count("parcels found", parcel[email])
        if parcel[email]:
            count("right when shown", is_parcel)
        if is_parcel:
            count("stage", stages[email].argmax() == emails.stage[email])
            for field, name in enumerate(("tracking", "order")):
                shown, answer = found[field].get(email, (0, ""))[1], emails.right[email].get(name)
                if answer:
                    count(f"{name} found", bare(shown) == bare(answer))
                if shown:
                    count(f"{name} right when shown", bare(shown) == bare(answer))
            if STAGES[emails.stage[email]] != "delivered":
                if any(emails.words[email]):
                    count("arrival found", best.get(email, (0, False))[1])
                if email in best:
                    count("arrival right when shown", best[email][1])
    return "  ".join(f"{name} {right[name] / asked[name]:.1%}" for name in asked)


def apply(emails, weights):
    tables = (emails.signs, emails.signs, emails.numbers.signs, emails.times.signs)
    return [(signs @ table + bias) / SCALE for signs, (table, bias) in zip(tables, weights)]


def fold_scores(task):
    emails, use = task
    return apply(emails, fit(emails, use))


def read(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def main():
    if sys.argv[1:] not in (["cross-validate"], ["write"]):
        raise SystemExit(__doc__)
    rows = [row for path in sorted(EMAILS.glob("*.jsonl")) for row in read(path)]
    emails = Emails(rows)
    first = np.flatnonzero(emails.copy == 0)
    if sys.argv[1] == "cross-validate":
        folds = [int(hashlib.sha256(row["id"].encode()).hexdigest(), 16) % FOLDS for row in rows]
        fold = np.array(folds)[emails.row]
        scores = None
        with ProcessPoolExecutor(FOLDS) as pool:
            fitted = pool.map(fold_scores, [(emails, fold != left_out) for left_out in range(FOLDS)])
            for left_out, found in enumerate(fitted):
                scores = scores or [np.zeros_like(table) for table in found]
                for all_scores, mine, of in zip(scores, found, (fold, fold, fold[emails.numbers.email], fold[emails.times.email])):
                    all_scores[of == left_out] = mine[of == left_out]
        print(grade(emails, scores, first))
        return
    weights = fit(emails, np.ones(len(emails.row), bool))
    path = SOURCE / "weights.rs"
    text = path.read_text()
    for name, (table, bias) in zip(("kind", "stage", "number", "time"), weights):
        (SOURCE / f"{name}s.bin").write_bytes(table.astype(np.int8).tobytes())
        shown = ", ".join(str(value) for value in bias)
        text = re.sub(rf"({name.upper()}_BIAS: [^=]+= )\[[^\]]*\]", rf"\g<1>[{shown}]", text)
    path.write_text(text)
    subprocess.run(["cargo", "fmt", "-p", "mail-parcels"], check=True, cwd=ROOT)
    print("emails that the fit saw:", grade(emails, apply(emails, weights), first))


if __name__ == "__main__":
    main()
