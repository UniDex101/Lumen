#!/usr/bin/env python3
"""
Log summarizer for repetitive logs (especially Cargo/Rust build and test output).

Collapses consecutive identical lines, strips ANSI codes, extracts important
sections (errors, warnings, test failures), and produces a concise summary
that keeps only what's different / notable.
"""

import argparse
import re
import sys
from collections import Counter, defaultdict
from itertools import groupby
from pathlib import Path


ANSI_ESCAPE = re.compile(r"\x1B(?:[@-Z\\-_]|\[[0-?]*[ -/]*[@-~])")


def strip_ansi(text: str) -> str:
    return ANSI_ESCAPE.sub("", text)


def normalize_line(line: str) -> str:
    """Light normalization: strip whitespace and common noise prefixes."""
    line = line.rstrip()
    # Remove leading/trailing whitespace
    line = line.strip()
    return line


def collapse_consecutive(lines):
    """Yield (line, count) for consecutive identical lines."""
    for line, group in groupby(lines):
        count = sum(1 for _ in group)
        yield line, count


def is_important(line: str) -> bool:
    lower = line.lower()
    keywords = (
        "error",
        "warning",
        "failed",
        "failure",
        "panic",
        "abort",
        "fatal",
        "exception",
        "test result:",
        "failures:",
        "running ",
        "finished",
        "ok",
        "FAILED",
    )
    return any(k in lower for k in keywords) or "error[" in lower


def extract_test_summary(lines):
    """Try to pull out Cargo test summary information."""
    summary = {
        "running": [],
        "results": [],
        "failures": [],
        "failed_tests": [],
    }
    in_failures = False
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("running ") and "test" in stripped:
            summary["running"].append(stripped)
        elif stripped.startswith("test result:"):
            summary["results"].append(stripped)
        elif stripped.startswith("failures:"):
            in_failures = True
            summary["failures"].append(stripped)
        elif in_failures:
            if stripped and not stripped.startswith("----") and not stripped.startswith("thread"):
                # Likely a failed test name or detail
                if not any(x in stripped.lower() for x in ("note:", "error:", "panicked")):
                    summary["failed_tests"].append(stripped)
            if stripped.startswith("test result:") or stripped.startswith("error:"):
                in_failures = False
        elif "FAILED" in stripped and "test " in stripped:
            summary["failed_tests"].append(stripped)
    return summary


def summarize(path: Path, max_unique: int = 200, collapse_threshold: int = 2):
    raw = path.read_text(errors="replace")
    lines = [strip_ansi(l) for l in raw.splitlines()]
    lines = [normalize_line(l) for l in lines if l.strip()]  # drop pure blanks

    if not lines:
        return "Log file is empty or contains only whitespace."

    # Collapse consecutive duplicates
    collapsed = list(collapse_consecutive(lines))

    # Collect unique lines (after collapse) with their total counts across the file
    unique_counts = Counter(line for line, _ in collapsed)

    # Important lines
    important = []
    seen_important = set()
    for line, count in collapsed:
        if is_important(line) and line not in seen_important:
            important.append((line, count))
            seen_important.add(line)

    # Cargo-specific summaries
    compiling = [l for l, c in collapsed if l.startswith("Compiling ") or l.startswith("Checking ")]
    downloading = [l for l, c in collapsed if l.startswith("Downloading ") or l.startswith("Downloaded ")]

    # Build the report
    out = []
    out.append(f"=== Log Summary: {path.name} ===")
    out.append(f"Original lines (non-blank): {len(lines)}")
    out.append(f"After consecutive collapse: {len(collapsed)}")
    out.append(f"Unique messages: {len(unique_counts)}")
    out.append("")

    # High-level Cargo / test info
    test_info = extract_test_summary([l for l, _ in collapsed])
    if test_info["results"]:
        out.append("--- Test Results ---")
        for r in test_info["results"]:
            out.append(f"  {r}")
        if test_info["failed_tests"]:
            out.append("  Failed tests:")
            for ft in test_info["failed_tests"][:50]:  # cap
                out.append(f"    - {ft}")
            if len(test_info["failed_tests"]) > 50:
                out.append(f"    ... and {len(test_info['failed_tests']) - 50} more")
        out.append("")

    if compiling:
        out.append(f"--- Compilation ---")
        out.append(f"  Compiled/checked {len(compiling)} crate(s)")
        # Show a few unique ones if not too many
        if len(compiling) <= 15:
            for c in compiling:
                out.append(f"  {c}")
        else:
            out.append(f"  (showing first 5 and last 5)")
            for c in compiling[:5]:
                out.append(f"  {c}")
            out.append("  ...")
            for c in compiling[-5:]:
                out.append(f"  {c}")
        out.append("")

    if downloading:
        out.append(f"--- Downloads ---")
        out.append(f"  {len(downloading)} download-related line(s)")
        out.append("")

    # Important / errors / warnings section
    if important:
        out.append("--- Important / Errors / Warnings / Status ---")
        for line, count in important[:100]:
            suffix = f"  (x{count})" if count >= collapse_threshold else ""
            out.append(f"  {line}{suffix}")
        if len(important) > 100:
            out.append(f"  ... and {len(important) - 100} more important lines")
        out.append("")

    # Remaining unique lines that weren't already shown as important, limited
    shown = set(line for line, _ in important)
    remaining = [(line, unique_counts[line]) for line, _ in collapsed if line not in shown]
    # Deduplicate while preserving order
    seen = set()
    unique_remaining = []
    for line, cnt in remaining:
        if line not in seen:
            seen.add(line)
            unique_remaining.append((line, cnt))

    if unique_remaining:
        out.append("--- Other Distinct Messages (collapsed) ---")
        for line, cnt in unique_remaining[:max_unique]:
            suffix = f"  (appeared {cnt} time(s))" if cnt >= collapse_threshold else ""
            out.append(f"  {line}{suffix}")
        if len(unique_remaining) > max_unique:
            out.append(f"  ... and {len(unique_remaining) - max_unique} more unique lines (use --max-unique to raise)")
        out.append("")

    out.append("=== End of Summary ===")
    return "\n".join(out)


def main():
    parser = argparse.ArgumentParser(
        description="Summarize a (repetitive) log file, keeping only what's different. "
                    "Works especially well on Cargo/Rust build and test logs."
    )
    parser.add_argument("logfile", type=Path, help="Path to the log file")
    parser.add_argument(
        "-o", "--output",
        type=Path,
        help="Write summary to this file instead of stdout",
    )
    parser.add_argument(
        "--max-unique",
        type=int,
        default=200,
        help="Maximum number of other unique lines to show (default: 200)",
    )
    parser.add_argument(
        "--collapse-threshold",
        type=int,
        default=2,
        help="Show repeat count when a line appears at least this many times (default: 2)",
    )
    args = parser.parse_args()

    if not args.logfile.is_file():
        print(f"Error: {args.logfile} is not a file", file=sys.stderr)
        sys.exit(1)

    summary = summarize(args.logfile, args.max_unique, args.collapse_threshold)

    if args.output:
        args.output.write_text(summary)
        print(f"Summary written to {args.output}")
    else:
        print(summary)


if __name__ == "__main__":
    main()
