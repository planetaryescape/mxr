"""Fit the weights that find the code in an email.

Run from the repository root:

    uv run --with numpy --with scipy python training/fit.py cross-validate
    uv run --with numpy --with scipy python training/fit.py write

See README.md next to this file.
"""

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
HELD_OUT = HERE.parent / "tests" / "held-out.jsonl"
BUCKETS = 1 << 16
PULL = 1.0
SCALE = 10
SHOW = 2.2
COPIES = 3
COPY_WEIGHT = 0.5
FOLDS = 5
UPPER = "ABCDEFGHJKLMNPQRSTUVWXYZ"
LOWER = "abcdefghjkmnpqrstuvwxyz"
DIGITS = "0123456789"


def characters(chance, alphabet, count):
    return "".join(chance.choice(alphabet) for _ in range(count))


def mixed(chance, alphabet, count):
    while True:
        text = characters(chance, alphabet, count)
        if any(c.isdigit() for c in text) and any(c.isalpha() for c in text):
            return text


def words(chance):
    part = lambda: chance.choice("bcdfghklmnprstvz") + chance.choice("aeiou")
    word = lambda: "".join(part() for _ in range(chance.randint(2, 3)))
    return "-".join(word() for _ in range(chance.randint(3, 4)))


SHAPES = {
    "3 digits": lambda c: characters(c, DIGITS, 3),
    "4 digits": lambda c: characters(c, DIGITS, 4),
    "5 digits": lambda c: characters(c, DIGITS, 5),
    "6 digits": lambda c: characters(c, DIGITS, 6),
    "7 digits": lambda c: characters(c, DIGITS, 7),
    "8 digits": lambda c: characters(c, DIGITS, 8),
    "10 digits": lambda c: characters(c, DIGITS, 10),
    "4 digits, hyphen, 6 digits": lambda c: f"{characters(c, DIGITS, 4)}-{characters(c, DIGITS, 6)}",
    "two groups of 3 digits": lambda c: f"{characters(c, DIGITS, 3)} {characters(c, DIGITS, 3)}",
    "3 digits, hyphen, 3 digits": lambda c: f"{characters(c, DIGITS, 3)}-{characters(c, DIGITS, 3)}",
    "digits shown one per line or with spaces between": lambda c: c.choice(" \n").join(
        characters(c, DIGITS, c.choice([4, 6, 6]))
    ),
    "4 capital letters": lambda c: characters(c, UPPER, 4),
    "5 capital letters": lambda c: characters(c, UPPER, 5),
    "6 small letters": lambda c: characters(c, LOWER, 6),
    "6 capital letters and digits": lambda c: mixed(c, UPPER + DIGITS, 6),
    "6 small letters and digits": lambda c: mixed(c, LOWER + DIGITS, 6),
    "6 letters of both cases with digits": lambda c: mixed(c, UPPER + LOWER + DIGITS, 6),
    "8 letters of both cases with digits": lambda c: mixed(c, UPPER + LOWER + DIGITS, 8),
    "8 letters of both cases": lambda c: characters(c, UPPER + LOWER, 8),
    "5 capital letters and digits": lambda c: mixed(c, UPPER + DIGITS, 5),
    "9 capital letters and digits": lambda c: mixed(c, UPPER + DIGITS, 9),
    "32 small hex characters": lambda c: mixed(c, "abcdef" + DIGITS, 32),
    "UUID": lambda c: "-".join(mixed(c, "abcdef" + DIGITS, size) for size in (8, 4, 4, 4, 12)),
    "12 capitals and digits in groups of 4": lambda c: "-".join(
        mixed(c, UPPER + DIGITS, 4) for _ in range(3)
    ),
    "two groups of 6 capitals/digits joined with a hyphen": lambda c: "-".join(
        mixed(c, UPPER + DIGITS, 6) for _ in range(2)
    ),
    "one letter, hyphen, 6 digits": lambda c: f"{c.choice(UPPER)}-{characters(c, DIGITS, 6)}",
    "two groups of 3 or 4 capitals/digits joined with a hyphen": lambda c: (
        f"{mixed(c, UPPER + DIGITS, 4)}-{mixed(c, UPPER + DIGITS, 4)}"
        if c.random() < 0.5
        else f"{mixed(c, UPPER + DIGITS, 3)}-{mixed(c, UPPER + DIGITS, 3)}"
    ),
    "3 or 4 invented words joined with hyphens": words,
    "16 capitals and digits in groups of 4": lambda c: "-".join(
        mixed(c, UPPER + DIGITS, 4) for _ in range(4)
    ),
}
RARE = {"16 capitals and digits in groups of 4", "32 small hex characters", "UUID"}
USUAL = [shape for shape in SHAPES if shape not in RARE]


def filled(row, copy):
    """The email with a made-up code in it, and that code. Copy 0 has the shape the author asked for."""
    if "shape" not in row:
        return {"subject": row["subject"], "text": row["text"]}, None
    chance = random.Random(f"{row['id']}/{copy}")
    code = SHAPES[row["shape"] if copy == 0 else chance.choice(USUAL)](chance)
    flat = " ".join(code.split())
    return {
        "subject": row["subject"].replace("{{CODE}}", flat),
        "text": row["text"].replace("{{CODE}}", code),
    }, re.sub(r"\s", "", code)


def bare(code):
    return re.sub(r"[\s-]", "", code or "").lower()


def reader():
    """Build the program that prints the signs of each email, and give its path."""
    cmd = ["cargo", "build", "--release", "-p", "mail-codes", "--features", "training", "--example", "signs"]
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


class Emails:
    """Every candidate in every email: the signs it has, and whether it is the code."""

    def __init__(self, rows, copies):
        asked, self.expect, self.origin, self.weight = [], [], [], []
        for index, row in enumerate(rows):
            for copy in range(copies if "shape" in row else 1):
                email, code = filled(row, copy)
                asked.append(json.dumps(email, ensure_ascii=False))
                self.expect.append((row["kind"], code))
                self.origin.append(index)
                self.weight.append(1.0 if copy == 0 else COPY_WEIGHT)
        shown = subprocess.run(
            [reader()],
            input="\n".join(asked),
            stdout=subprocess.PIPE,
            text=True,
            check=True,
        ).stdout.splitlines()
        columns, starts, self.email, self.codes, answers = [], [0], [], [], []
        for number, line in enumerate(shown):
            kind, code = self.expect[number]
            for candidate, places in json.loads(line):
                columns += places
                starts.append(len(columns))
                self.email.append(number)
                self.codes.append(candidate)
                right = code is not None and bare(candidate) == bare(code)
                answers.append(-1 if right and kind == "a" else int(right))
        self.signs = sparse.csr_matrix(
            (np.ones(len(columns)), columns, starts), shape=(len(self.codes), BUCKETS)
        )
        self.email, self.answers = np.array(self.email), np.array(answers)
        self.origin, self.weight = np.array(self.origin), np.array(self.weight)


def fit(emails, use):
    rows = np.flatnonzero(use[emails.email] & (emails.answers >= 0))
    signs, answers = emails.signs[rows], emails.answers[rows]
    weights, by_sign = emails.weight[emails.email[rows]], signs.T.tocsr()

    def loss(flat):
        scores = signs @ flat[:-1] + flat[-1]
        cost = (weights * np.logaddexp(0, np.where(answers > 0, -scores, scores))).sum()
        slope = weights * (1 / (1 + np.exp(-np.clip(scores, -50, 50))) - answers)
        gradient = np.append(by_sign @ slope + 2 * PULL * flat[:-1], slope.sum())
        return cost + PULL * (flat[:-1] ** 2).sum(), gradient

    found = minimize(loss, np.zeros(BUCKETS + 1), jac=True, method="L-BFGS-B", options={"maxiter": 500}).x
    return np.clip(np.round(found[:-1] * SCALE), -127, 127), round(found[-1] * SCALE)


def grade(emails, scores, which, show=SHOW):
    best = {}
    for row, number in enumerate(emails.email):
        if number not in best or scores[row] > scores[best[number]]:
            best[number] = row
    count = dict.fromkeys(("right", "wrong", "missed", "false", "later"), 0)
    for number in which:
        kind, code = emails.expect[number]
        row = best.get(number)
        shown = row is not None and scores[row] >= show
        if kind == "s":
            right = shown and bare(emails.codes[row]) == bare(code)
            count["right" if right else "wrong" if shown else "missed"] += 1
        elif shown:
            count["later" if kind == "a" else "false"] += 1
    found = count["right"] / max(1, count["right"] + count["wrong"] + count["missed"])
    right = count["right"] / max(1, count["right"] + count["wrong"] + count["false"])
    return f"finds {found:.1%}  right when shown {right:.1%}  {count}"


def fold_scores(task):
    emails, use = task
    weights, bias = fit(emails, use)
    return (emails.signs @ weights + bias) / SCALE


def read(paths):
    return [json.loads(line) for path in paths for line in path.read_text().splitlines()]


def main():
    if sys.argv[1:] not in (["cross-validate"], ["write"]):
        raise SystemExit(__doc__)
    rows = read(sorted(EMAILS.glob("*.jsonl")))
    emails = Emails(rows, COPIES)
    first = np.flatnonzero(emails.weight == 1.0)
    if sys.argv[1] == "cross-validate":
        folds = [int(hashlib.sha256(row["id"].encode()).hexdigest(), 16) % FOLDS for row in rows]
        fold = np.array(folds)[emails.origin]
        scores = np.zeros(len(emails.codes))
        with ProcessPoolExecutor(FOLDS) as pool:
            fitted = pool.map(fold_scores, [(emails, fold != left_out) for left_out in range(FOLDS)])
            for left_out, found in enumerate(fitted):
                mine = fold[emails.email] == left_out
                scores[mine] = found[mine]
        for show in (1.0, 2.0, SHOW):
            print(f"at {show}:", grade(emails, scores, first, show))
        return
    weights, bias = fit(emails, np.ones(len(emails.expect), bool))
    (SOURCE / "signs.bin").write_bytes(weights.astype(np.int8).tobytes())
    path = SOURCE / "weights.rs"
    path.write_text(re.sub(r"(BIAS: i32 = )-?\d+", rf"\g<1>{bias}", path.read_text()))
    print("emails that the fit saw:", grade(emails, (emails.signs @ weights + bias) / SCALE, first))


if __name__ == "__main__":
    main()
