# progress

## Overview
The `progress` directory implements a self-contained repository progress dashboard, snapshot synchronizer, and integrity verifier backed by `progress/progress.json`. `progress/progress.py` validates schemas, renders deterministic inline-only HTML (`progress/index.html`), checks offline/online repository and GitHub snapshot invariants, and verifies external artifact publication proofs. `progress/sync.py` queries GitHub GraphQL and REST APIs via `gh` to refresh `progress/progress.json` issue/PR/release facts and derived ticket sections before regenerating and verifying the output page.

## Interface
- [progress.py:main] CLI entry point supporting commands `init`, `refresh`, `render`, `check`, and `publish` with flags `--repository`, `--title`, `--live`, `--publication`, `--adapter`, and `--receipt`
- [progress.py:CONFIG] (`'progress/progress.json'`), [progress.py:ROOT], and [progress.py:STATUSES] (`{'done', 'in_progress', 'blocked', 'planned', 'unverified'}`)
- [progress.py:schema] validates `progress/progress.json` schema v1 structure, repository specs, tracked pulls/issues, facts, unique section/item IDs, statuses, and evidence refs (`pull`, `issue`, `release`, `commit`, `file`, `note`)
- [progress.py:HTML] (`HTMLParser` subclass) scans HTML, SVG, CSS, and JS via `resource`, `css`, `javascript`, `handle_starttag`, `handle_startendtag`, `handle_endtag`, and `handle_data`
- [progress.py:check] runs `schema`, `paths-in-repo`, `regenerate`, `self-contained`, `relative-links`, `legacy-terms`, `repo-links`, optional `publication`, and `--live` checks (`live-facts`, `repo-visibility`)
- [progress.py:live], [progress.py:live_matches], [progress.py:progress_pull], [progress.py:progress_ancestry], [progress.py:github], [progress.py:github_files], [progress.py:outside_progress] fetch and verify GitHub REST API state via `gh api`
- [progress.py:builtin], [progress.py:generate], [progress.py:regenerate] render built-in or custom-renderer outputs and verify deterministic regeneration
- [progress.py:publication] verifies external artifact publication proofs (commit SHA, HTTPS URL, version match, file SHA-256 digests, and readback directory contents)
- [progress.py:safe_path], [progress.py:paths], [progress.py:relative_target], [progress.py:resource_document], [progress.py:resources], [progress.py:links], [progress.py:contained], [progress.py:texts], [progress.py:forbidden], [progress.py:repo_links] enforce repo-relative paths, local link resolution, inline-only resources, and term/link policies
- [progress.py:normalized_css], [progress.py:css_urls], [progress.py:srcset_urls], [progress.py:html_files], [progress.py:require], [progress.py:write_json], [progress.py:run] provide CSS/srcset parsing, assertion, JSON writing, and subprocess helpers
- [sync.py:REPO] (`'semantic-craft/owltype-macos'`), [sync.py:GROUPS] (`pinyin`, `wubi`, `followup`, `rust-business`), and [sync.py:TITLES] define tracked GitHub issue groups and section titles
- [sync.py:fetch_snapshot], [sync.py:paginate_pull_request], [sync.py:checked_pr_node], [sync.py:run] query GitHub GraphQL for default branch, tracked issues, open PRs with paginated files/commits, and recent releases
- [sync.py:main] CLI entry point (`argparse.ArgumentParser` with no custom flags) that refreshes `progress/progress.json` from GitHub and runs `progress/progress.py render` and `progress/progress.py check`

## Invariants
- [progress.py:schema] requires `schema_version == 1`, `owner/name` repository format, unique `inputs`/`outputs` with `page in outputs`, globally unique `[a-z0-9-]+` section/item IDs, statuses in `STATUSES`, and tracked/open-PR/known-release backing for `pull`/`issue`/`release` evidence refs
- [progress.py:safe_path] forbids backslashes, absolute paths, `..` components, drive-letter prefixes, and symlinks resolving outside `ROOT` ([progress.py:paths] applies this to `page`, `outputs`, `inputs`, and `renderer`); [progress.py:relative_target] forbids schemes, leading `/`, and backslashes, normalizes `..` via `os.path.normpath`, and requires the resolved path to remain inside `ROOT`
- [progress.py:github_files] rejects listings with `>= 3000` files or a final page of `100` items to prevent truncated GitHub API file lists
- [progress.py:progress_pull] treats an open PR as progress-only only if `head.sha`, `base.sha`, and `changed_files` remain unchanged across `/files` pagination, `changed_files == len(files) > 0`, and all paths stay under `progress/` without `.` or `..` segments
- [progress.py:progress_ancestry] requires `facts.main` to be a 40-char lowercase hex SHA that is an ancestor (`identical` or `ahead`) of live default-branch `head`, with every intervening commit modifying only paths under `progress/`
- [progress.py:HTML] and [progress.py:contained] forbid external `http`/`https`/`//` URLs, `base[href]`, `on*` or `ping` attributes, duplicate HTML attributes, external scripts/stylesheets/CSS `@import` in HTML outputs, CSS string `image-set()`/`src()`, and runtime network/worker/local-path patterns (`fetch`, `XMLHttpRequest`, `import()`, `WebSocket`, `EventSource`, `sendBeacon`, `importScripts`, `Worker`, `SharedWorker`, `/Users/`, `/home/`, `file://`, `C:\`)
- [progress.py:forbidden] and [progress.py:repo_links] reject prohibited terms across all non-binary tracked files and restrict `github.com/<owner>/<name>` links to `repository` or `related_repositories`
- [progress.py:generate] and [progress.py:regenerate] require rendered output paths to equal `c['outputs']` exactly and match committed files byte-for-byte
- [progress.py:main] (`publish`) requires `--adapter artifact`, `--publication`, `--receipt`, clean git status at `proof['source']['commit_sha']`, and receipt path outside `ROOT`; [progress.py:publication] checks `readback.version_id == publish.version_id`, exact file set equality with `links(c, True)`, SHA-256 digests, and readback file bytes
- [sync.py:checked_pr_node] and [sync.py:paginate_pull_request] abort if PR `headRefOid`, `baseRefOid`, or `totalCount` changes during pagination, if cursors repeat/empty, or if node identities do not match `totalCount`
- [sync.py:fetch_snapshot] recursively rejects any GraphQL response field with `hasNextPage` or `hasPreviousPage` set, preventing truncated snapshots
- [sync.py:main] preserves non-generated sections in `progress/progress.json` outside `{'contract', *GROUPS}` and computes issue status deterministically from state, assignees, blockers, and labels

## Side Effects
- [progress.py:github], [progress.py:live], [progress.py:check] (`--live`), and [progress.py:main] (`publish`) invoke external `gh api`, `gh repo view`, `git rev-parse HEAD`, and `git status --porcelain --untracked-files=all` subprocesses
- [progress.py:generate] executes custom renderer script `[sys.executable, '-B', str(ROOT / c['renderer']), '--out', str(dest)]` when `c['renderer']` is set and writes outputs to a temporary directory
- [progress.py:main] (`init`) creates `progress/` under `Path.cwd()`, writes `progress/progress.json`, copies `progress/progress.py`, and writes `progress/index.html`
- [progress.py:main] (`refresh`) overwrites `progress/progress.json` with updated `facts` and UTC `observed_at` when live GitHub facts differ
- [progress.py:main] (`render`) renders outputs in a temporary directory and copies them into `ROOT / p` for each path in `c['outputs']`
- [progress.py:main] (`publish`) writes the external publication receipt JSON to `--receipt` outside `ROOT`
- [progress.py:check] writes failure diagnostics to `sys.stderr`; [progress.py:main] writes status or error output to `sys.stdout`/`sys.stderr`
- [sync.py:run], [sync.py:fetch_snapshot], [sync.py:checked_pr_node], and [sync.py:main] execute `gh api graphql` and `gh api repos/semantic-craft/owltype-macos/pulls/<n>` subprocesses
- [sync.py:main] overwrites `progress/progress.json` with refreshed `tracked.issues`, `observed_at`, `facts`, `sections`, and `inputs`, then runs `python3 progress/progress.py render` and `python3 progress/progress.py check` (updating rendered outputs on disk) and prints a summary to `sys.stdout`

## Verification
- Run: `python3 progress/progress.py check` (also invoked by `scripts/gate.sh` `progress_check`)
