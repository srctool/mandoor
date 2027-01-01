# Mandoor

A cross-platform Rust and GPUI desktop coordinator for coding workers. The current build runs deterministic mock sessions. It can exercise queues, input, approvals, failures, cancellation and recovery without writing to project files. An opt-in Codex CLI adapter supports reviewed read-only prompts. Live model verification is still pending. Release checks are available in Settings. See [NEXT.md](NEXT.md) for the single active checkpoint.

## Run locally

Use Rust 1.100 or newer and Git. On macOS install Xcode command line tools. On Windows use the MSVC toolchain with Visual Studio C++ Build Tools and Windows SDK. On Ubuntu install the build and display dependencies listed in [desktop CI](.github/workflows/desktop.yml). Linux needs a graphics session and Vulkan support.

```sh
cargo run --locked
cargo run --locked --features production
```

The first command starts Mandoor Dev. The second starts Mandoor. The production feature selects the application identity independently of optimization. The executables built by Cargo share a target filename. Use separate packages to run both together.

| System | Package commands (replace FLAVOR with dev or prod) | Settings parent |
| --- | --- | --- |
| macOS | `scripts/package-macos.sh FLAVOR` | `~/Library/Application Support` |
| Linux | `scripts/package-linux.sh FLAVOR` | `$XDG_CONFIG_HOME` or `~/.config` |
| Windows | `./scripts/package-windows.ps1 FLAVOR` | `%LOCALAPPDATA%` |

Local macOS bundles are under `target/apps`. They are ad hoc signed for local use only. Linux archives and Windows ZIPs are under `target/packages`. The Linux tarball contains a usr/ tree with the launcher and icon. The Windows build embeds a flavor-specific ICO. The native CI workflow builds on all three systems. A passing cross-target check alone does not certify desktop behavior.

## Desktop status icon

Find Mandoor in the macOS menu bar, the Windows notification area (system tray), or a Linux panel supporting StatusNotifierItem. Use **Open Mandoor** or **Open Mandoor Dev** to focus or reopen the window. **Quit Mandoor UI** removes the icon and leaves running tasks and pending requests with the background runtime. If a tray host is unavailable, reopen Mandoor from the normal app launcher.

## First session

1. In Settings choose a local coordinator folder. One option is a checkout of [mandoor-coordinator](https://github.com/iamutaki/mandoor-coordinator). Check the current selection with `cargo run --locked -- --check-config`.
2. In Projects choose Add Project. Register the root once for a standalone repository, monorepo or parent with submodules. Select a default role and leave the agent ID set to `mock`.
3. Use Workers & Capabilities to customize or duplicate a role, add context and references, or disable a role for this project. Apply the draft, then save the project. Clear Max Workers to restore the default of four. The global limit is twelve.
4. In New Task select Task. Search Worker roles and select one or more. Open Edit assignments and choose Add instance to repeat a role. Each instance has separate agent, model and instruction fields. Select Input, Approval, Pause, and Fail for four instances. Review the configuration and start the simulation. In Dashboard → Overview expand the project to see its workers. Switch to Network to inspect a role across projects. Open individual task details to answer requests, acknowledge failures, or cancel.
5. Close and reopen the window. The independent runtime continues active work. It exits after 20 seconds without clients when there are no unfinished instances. A waiting or interrupted simulation keeps a slot until it resumes or is cancelled.

Select **Default workers** with the searchable list in Projects. A hidden selection stays selected when filtering. Toggle a checkmark to remove it. Disabling a worker also removes the default assignment. **Add files** accepts multiple UTF-8 text files up to 512 KiB each under the project root. Only explicitly chosen files appear in the reference picker. Each worker can also select a project reference. Mandoor revalidates paths on resolution.

In a multi-worker task, use **Cancel worker** to stop one instance and invalidate only its pending request. **Cancel task** stops all cancellable instances. Use **Need Input** for mock text, clarification, confirmation and single or multiple choice requests. Review simulated write approvals under **Need Approval**. Unknown prompts and authentication requests never accept credentials or an automatic approval. Cancel the affected simulation to release its slot.

## Launch checks

A review lists every prerequisite as **Passed**, **Failed** or **Unverified** with a reason. It covers the project folder, coordinator, each worker's settings and permissions, workspace conflicts and capacity. Codex runs add the executable, sign-in and model access. A failed check blocks the launch. Fix the listed items and review again. Mock Ask and Plan prompts run the same checks and show them only when something fails. Mandoor resolves the settings again at launch, so a change after the review still blocks it.

If the coordinator folder moves, Settings keeps the saved path and lets you browse to the new location. The old selection stays until the new folder passes validation. When a shared role or agent disappears, **Coordinator** and the project settings list the affected defaults and customized workers. Running sessions keep the settings they started with.

Use Tab and Shift+Tab to move through the sidebar, buttons and lists. Enter or Space activates the focused item. The focus ring appears only during keyboard use.

## Ask, Plan and Task

Use **Ask** for a mock answer about the assignment or **Plan** for simulated steps and checks. Both deny project writes even after recovery. Switching modes keeps your prompt and project. **Draft plan** and **Draft task** copy the previous result into a new editable prompt. If a plan lists work items, **Draft task** also fills in their roles, instructions, write scopes and order. Neither starts work. In **Task**, choose **Review task** and check the resolved assignments before choosing **Start task**.

### Files and images in the prompt

Type `@` to reference a file from the selected project. Keep typing to filter, use the arrow keys and press Enter to insert it or Escape to close the list. Hidden files, files ignored by Git and links are left out. Each worker receives the text of every referenced file, up to 512 KiB per file. Select a reference below the prompt to remove it.

Paste an image or copied files into the prompt, or choose **Attach file**. Mandoor keeps private copies in `attachments/` inside the app's data folder, up to 10 files of 10 MB each, and checks them again at launch. Old copies are removed when the runtime starts, a day after you add them and once no unfinished task needs them. Attachments never go to the coordinator or the history folder. The mock accepts attachments without reading them. Codex runs refuse them for now, so use `@` to send project text.

### Parallel work and release decisions

In **Task**, open **Edit assignments** and choose what each worker **Waits for**. An empty list starts at once, so independent workers run in parallel within capacity. **Later** makes a worker wait for everything that would run beside it, and **Earlier** undoes that. Task details show which results each worker received.

If a worker fails or is cancelled, only the work that waits for it is held. Everything else continues. Choose **Retry** to start a new attempt with the same reviewed settings, or cancel the held workers. **Choose another role** starts the same work with a different role that has the same write policy.

The mock scenario **Edit** shows how parallel file changes work. It needs a Git project with at least one commit and no submodules. Each Edit worker commits one line to `mandoor-simulation/` in its own worktree and branch. Mandoor merges finished work into `mandoor/<task>/combined`, and later workers start from that result. Your branch, staged files and uncommitted changes stay as they are. Uncommitted files are not part of the worktrees, and the review warns you about them.

Use **Write scope** to list the files and folders a worker may change, such as `src/api, docs`. An empty scope covers the whole project. The review warns when workers that run at the same time could change the same files. If a worker changes anything else, its work waits under **Need Approval** until you choose **Accept changes** or **Retry**.

To test every merge, set **Check after each merge** in the project settings, for example `cargo test`. The command runs in Mandoor's combined worktree with your account's access and stops after 10 minutes. Work that does not pass is left out of the combined branch until you retry it. Files that the command creates must be ignored by Git.

The review also lists files that Git ignores, such as `.env` or installed dependencies, because the worktrees will not contain them. Mandoor never copies them.

Two Edit workers with the same role change the same file, so the second one conflicts. Choose **Retry** to repeat it on top of the combined result. When the task completes, Mandoor removes the combined worktrees and keeps the combined branch for you to merge or delete. Worktrees with uncommitted files or commits that were not combined stay on disk with the reason shown in task details.

Task details end with a **Timeline**. It shows who was given each piece of work, when and why, with one bar per worker for waiting, working and waiting for you. Filter it by kind or worker, select a row for the exact date and source, or copy it as text. A reason that comes from a worker is a claim that Mandoor has not checked.

Turn on **Release decision** to review the final result yourself. At least one worker must have **Deny** as its write policy and wait for every worker that can write. Set that policy for the role in the project settings. When all workers finish, the task moves to **Need Approval** and shows a candidate ID covering the prompt, attachments, resolved settings, every result and the combined commit. **Approve** or **Reject** applies to that candidate only, is final and publishes nothing. An enabled history folder receives the summary after your decision. All of this currently runs on the mock adapter.

## Codex CLI preview

The built-in agent ID `codex` is available when the coordinator has no profile with that ID. You can also supply a uniquely named profile with `adapter: codex` and an optional model. Executable paths stay in each flavor's local `settings.yaml`. The starter coordinator can remain unchanged.

1. Install a compatible native [Codex CLI](https://developers.openai.com/codex/cli/reference/) and sign in with `codex login`. Use the same user account as the desktop. The adapter does not forward shell API key variables.
2. Select your coordinator, then open **Settings → Codex CLI**. Check the absolute path to a trusted `codex` or `codex.exe` executable before choosing **Check & enable**. This runs a CLI version check and a local login check. The optional command `mandoor --check-codex /absolute/path/to/codex` performs those checks without enabling the adapter.
3. In **New Task**, select **Ask** or **Plan**, choose a project and role, open **Edit assignments**, and enter agent ID `codex`. Leave Model blank for inherited defaults. You can instead save a project or worker default. **Task** requires the mock adapter in this build.
4. Review the prompt and every worker's resolved context. **Send to Codex** authorizes sending the project name, role, instructions, references and prompt to the provider for each Codex worker. This consumes model quota. Exclude sensitive files and credentials. Login is checked again before disclosure. Model entitlement can still fail at execution.

The runtime launches [non-interactive Codex](https://developers.openai.com/codex/noninteractive/) with a temporary working directory, read-only sandbox, user configuration disabled, ephemeral sessions, and search, shell, hooks, plugins, apps and subagents disabled. The prompt travels through stdin. It cannot browse the project to fill gaps in the supplied context. Completed message events update the session. Raw stderr and reasoning are discarded. Interactive input, approvals, writes and automatic retries are unavailable in this adapter.

**Sessions** and the task details show process status and elapsed time since the last CLI event. A quiet worker stays active. Silence never triggers cancellation or retry. When the CLI reports token counts, Mandoor saves input, cached input and output counts per worker in the local journal. These counts measure usage for the turn. Account limits remain unknown.

A UI restart reconnects to the runtime. An abrupt runtime restart leaves dispatched Codex work **Interrupted**. **Verify stop & mark failed** checks for the previous process group on Unix or the previous PID on Windows before releasing the slot. This cannot recover the original answer. Windows uses [job objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) configured to stop their processes when the runtime closes. A queued worker can still start after restart if the reviewed executable matches. A changed or disabled executable blocks it. Native Windows and Linux testing is pending.

## YAML configuration

Use **Settings → Validate & use folder** to save a coordinator selection. Mandoor writes `settings.yaml` under the platform's settings parent listed above, in either `Mandoor Dev/` or `Mandoor/`. If editing by hand, replace the example path with the absolute path on this computer. On Windows, use a single-quoted path such as `'C:\Dev\mandoor-coordinator'`.

```yaml
schema_version: 1
idle_warning_seconds: 120
coordinator:
  source: local
  path: /path/to/mandoor-coordinator
```

To use a repository instead, enter its address under **Settings → Git repository** and choose **Fetch & use**. Git must be installed. Mandoor copies the default branch into `coordinators/` under the flavor's settings directory, validates it and then selects it. **Fetch latest** repeats this for a newer commit. Nothing updates in the background, and a failed fetch keeps the current coordinator. Private repositories use your existing Git credential helper or SSH key. Addresses containing credentials are rejected. The settings file then records `source: git`, the address as `url` and the local copy as `path`. Edit the source repository instead of the copy.

The optional `idle_warning_seconds` must be a positive integer and defaults to 120. Enabling Codex in Settings adds `codex_cli` with the absolute executable path to this file. Leave it absent to keep Codex off.

The starter checkout uses the following `coordinator.yaml`. Its 12 editable roles share the independence rules, SDLC and parallel orchestration instructions. A custom coordinator can supply its own rules and roles. The coordinator cannot define stages yet. Assign them for each task in **New Task**.

```yaml
schema_version: 1
name: Mandoor Coordinator
instructions: agent.md
rules:
  - rules.md
  - SDLC.md
  - ORCHESTRATION.md
workers_dir: worker
agents: []
```

Keep manifest paths relative to the checkout. Rules load in the order listed. Each `worker/*.md` defines a role. Store project-specific context and permissions in Project Settings. After editing YAML, use **Settings → Reload**. Check the files on disk with `cargo run --locked -- --check-config` for dev or `cargo run --locked --features production -- --check-config` for prod.

Mandoor checks each basename in order of preference, first `.yaml`, then `.yml`, then legacy `.json`. Fix an invalid file before reloading. Saving a legacy selection creates `settings.yaml` and preserves the old file. The app never rewrites a shared manifest. To migrate an old checkout, convert the manifest to YAML with the same fields and move the old file outside the checkout after validation.

## Local storage and verification

Each flavor uses a separate directory named after the app. Set `MANDOOR_DATA_DIR` to an absolute parent directory to isolate a test run. Keep the path short enough for the local socket. The runtime stores an event journal in `runtime/state.json`. It contains local task descriptions and resolved context, including referenced text. Do not include credentials or sensitive files. Mandoor never uploads this journal.

### Task history folder

History stays in the local journal by default. To also keep readable summaries, open a project and set **Task history folder**. The setting applies to tasks started after you save it. Each finished task becomes one Markdown file with YAML metadata. It contains the project name, prompt, worker roles, agents, models, outcomes, times, token counts, final results and the task's timeline. Resolved instructions, references, replies, project paths and provider session IDs are left out. Keep credentials out of prompts because the summary includes them as written.

Choose an existing folder outside your projects, Mandoor's own data and the coordinator. Mandoor rejects any checkout that shares the coordinator's Git repository or one of its remotes. This check needs Git when both folders are in repositories.

If the folder belongs to its own Git repository, turn on **Commit summaries** to commit each new file there with your Git identity. Mandoor refuses a repository shared with any registered project. Each commit contains only the summary, so your other staged changes stay staged. Hooks and commit signing are skipped. Mandoor never pushes. If a commit fails, the file stays in place and the commit is retried.

If the folder is unavailable, the task result is unaffected. The project shows the error and Mandoor retries while the runtime is open and after the next start. Clearing the setting stops further summaries, including any still waiting. Existing files are never replaced or deleted.

### Recovery after a crash

At startup, Mandoor checks the journal version, checksum, event sequence and worker assignments before scheduling work. Existing version 1 journals upgrade to version 2 on the next write. After that upgrade, use a build that understands version 2. If recovery stops, preserve the entire runtime directory, including hidden files, before restoring a known good backup. A staged file is never promoted automatically.

Open **Sessions** to see recovered workers and the last confirmed step. Pending questions and approvals retain their original IDs. If the runtime stopped between a simulated approval and its confirmation, the worker is marked **Interrupted** and holds its slot. Review the task before cancelling it. Resending the approval and resuming that worker are blocked. Ordinary disconnected mock workers can be resumed.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --no-default-features --features production
cargo run --locked -- --smoke
```

The IPC test needs permission to bind a local socket. Set `MANDOOR_TEST_WINDOW=1` before running `cargo test --locked --test ipc -- --nocapture` to open GPUI with an isolated test project and ten workers. The test closes the window, restarts the test runtime and checks seven outstanding requests. The temporary repositories in the layout tests use local Git operations only.

For compile coverage, install the Rust target and run `cargo check --locked --no-default-features --all-targets --target TARGET` with and without `--features production`. Targets are `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-gnu`. Use the native desktop workflow to exercise GPUI and packaging.

## Worker policy and desktop checks

The optional coordinator YAML block below requires approval for simulated writes. The values are `allow`, `ask` and `deny`. Coordinator, project, worker and assignment rules combine by taking the most restrictive value. The mock backend never writes to project files. Only the latest UI review is actionable. Review again if another preview or a settings change invalidates it.

```yaml
policy:
  writes: ask
```

Run `cargo test --locked --test ipc forced_ui_exit -- --ignored --nocapture` on a native display. Repeat with `--features production` before `--test`. The test kills only its GPUI child and checks the same runtime after 22 seconds disconnected. It checks a separate CLI fixture process and mock requests. Run `cargo test --locked --test ipc desktop_keyboard -- --ignored --nocapture` to exercise selection, filtering, repeated roles, the edited Ask → Plan → Task flow and the CLI review screen. The IPC suite uses `rustc` to build a local stand-in from `tests/fixtures/codex.rs`. These tests never require a live provider account.

## Settings → Updates

The desktop checks [GitHub Releases](https://docs.github.com/en/rest/releases/releases#list-releases) for [srctool/mandoor](https://github.com/srctool/mandoor/releases) in the background on opening the window. **Check for Updates** repeats the check. GitHub receives a public metadata request without project data or credentials. Network errors allow retry. Smoke runs use a local fixture. The newest published stable version with an uploaded asset for this flavor, OS and CPU wins. Example package names include `mandoor-dev-macos-arm64-v1.10.0.zip`, `mandoor-prod-windows-x86_64-v1.10.0.zip` and `mandoor-prod-linux-x86_64-v1.10.0.tar.gz`.

**Later** hides the sidebar reminder and keeps the offer in Settings. **View release** opens the release page. Only **Update Now** initiates an in-app download. This requires a macOS distribution build with the expected signing team compiled in, an uploaded asset with a SHA-256 digest, write access beside the installed app and the macOS verification tools including `xcrun stapler`. Ad hoc, Windows and Linux builds support release discovery only.

Mandoor checks the download size and digest, bundle ID, version, signing requirement, stapled ticket, Gatekeeper assessment and architecture. Outstanding workers and pending requests defer installation. After an idle check under the runtime lock, the installer exchanges the bundles atomically, retains the previous app in a hidden sibling directory named `.mandoor-update-*` and attempts to relaunch. A spawn error triggers rollback. A real signed upgrade still requires verification before distribution.

## macOS distribution

From a clean tagged checkout, run `scripts/release-macos.sh prod vX.Y.Z --check` to check an existing bundle's metadata without submission. Substitute `dev` to check the other flavor. The distribution command without `--check` requires `MANDOOR_SIGN_IDENTITY`, `MANDOOR_TEAM_ID` and a Keychain profile named by `MANDOOR_NOTARY_PROFILE`. It submits the app to Apple, validates the unpacked archive and leaves the ZIP in `target/distribution` for separate publication. See [Apple's notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow).
