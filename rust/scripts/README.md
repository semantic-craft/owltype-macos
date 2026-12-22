# scripts

## Overview
`rust/scripts` provides build-time Python utilities to fetch and verify pinned OpenCC compilation inputs for the Rust workspace. `download_retry.py` implements an exponential-backoff retry wrapper over `urllib.request.urlopen` for transient network and GitHub CDN failures, while `fetch_opencc.py` validates `resources/opencc.lock.json`, reuses or populates `target/opencc/<commit>` (or an offline source directory), and enforces byte-size, SHA-256, and license parity invariants.

## Interface
- [download_retry.py:FIRST_DELAY,MAX_DELAY,MAX_RETRIES,RETRY_DELAYS,RETRY_BUDGET] Retry backoff and budget constants (2s initial, 60s max delay, 7 max retries, 600s total budget)
- [download_retry.py:transient] Predicate returning True for HTTP 429/5xx, non-cert-verification URLError, TimeoutError, and ConnectionError
- [download_retry.py:urlopen] Retry wrapper around urllib.request.urlopen(url, timeout) with exponential backoff and budget cap
- [fetch_opencc.py:ROOT,LOCK] Module path constants resolving repository rust root and resources/opencc.lock.json
- [fetch_opencc.py:read_lock] Lockfile parser and schema validator for OpenCC pinned inputs
- [fetch_opencc.py:matches] File size and SHA-256 verification helper against a lock entry
- [fetch_opencc.py:prepare] Cache verifier and atomic downloader writing verified OpenCC inputs into target directory
- [fetch_opencc.py:ensure_opencc] Top-level orchestrator resolving cache/source dir, offline env/flags, and LICENSE parity check
- [fetch_opencc.py:--offline,MSIME_OPENCC_SOURCE_DIR,MSIME_OPENCC_OFFLINE,CARGO_NET_OFFLINE] CLI flag and environment variables controlling offline mode and custom source directory

## Invariants
- [download_retry.py:transient] HTTP statuses outside 429 and >=500 (e.g., 403/404) and ssl.SSLCertVerificationError are non-transient and propagate immediately without retry
- [download_retry.py:urlopen] Only opening the HTTP response is retried; elapsed time plus next delay must not exceed RETRY_BUDGET (600s) using time.monotonic()
- [fetch_opencc.py:read_lock] Lockfile must have version==1, repository=="https://github.com/metasequoiaime/msime-dictionary", 40-char lowercase hex commit, unique paths matching sources/opencc/[A-Za-z][A-Za-z0-9_.]*, int size in (0, 2_000_000], and 64-char lowercase hex sha256
- [fetch_opencc.py:prepare] When offline or source is True, missing or mismatched files raise FileNotFoundError or ValueError without network access; when source is True, directory must already exist
- [fetch_opencc.py:prepare] Downloads stream into a same-directory temp file, abort immediately if bytes read exceed entry["size"], verify size and SHA-256 before atomic temporary.replace(target), and unlink the temp file in finally
- [fetch_opencc.py:ensure_opencc] Prepared directory's LICENSE file must match resources/licenses/OpenCC-Apache-2.0.txt byte-for-byte before returning

## Side Effects
- [download_retry.py:urlopen] Issues outbound HTTP(S) GET requests via urllib.request.urlopen, closes failed HTTPError responses, sleeps via time.sleep, and writes retry/failure diagnostics to sys.stderr
- [fetch_opencc.py:read_lock] Reads resources/opencc.lock.json from disk
- [fetch_opencc.py:matches] Stats and reads full file bytes from disk to compute SHA-256
- [fetch_opencc.py:prepare] Creates target cache directories (mkdir), opens HTTP(S) downloads from raw.githubusercontent.com via download_retry.urlopen, writes/unlinks NamedTemporaryFile in target directory, and atomically replaces target files on disk
- [fetch_opencc.py:ensure_opencc] Reads OS environment variables (MSIME_OPENCC_SOURCE_DIR, MSIME_OPENCC_OFFLINE, CARGO_NET_OFFLINE) and reads LICENSE files from disk
- [fetch_opencc.py:__main__] Prints resolved directory path to stdout or error messages to stderr and terminates process with sys.exit(1) on OSError/ValueError

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml`
