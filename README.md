# Mandoor

A cross-platform Rust and GPUI desktop coordinator for coding workers. The current build runs deterministic mock sessions. It can exercise queues, input, approvals, failures, cancellation and recovery without writing to project files. An opt-in Codex CLI adapter supports reviewed read-only prompts. A synthetic Ask and Plan passed with a real login on macOS arm64 dev. Codex Task remains disabled. Claude Code and Hermes Agent support setup checks and local Ask and Plan previews. Release checks are available in Settings. See [NEXT.md](NEXT.md) for the single active checkpoint.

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
5. Close and reopen the window. The independent runtime continues active work. It exits after 20 seconds without clients when there are no unfinished instances. A waiting or interrupted simulation keeps a slot until it resumes, is cancelled or reaches a configured reply deadline.

Select **Default workers** with the searchable list in Projects. A hidden selection stays selected when filtering. Toggle a checkmark to remove it. Disabling a worker also removes the default assignment. **Add files** accepts multiple UTF-8 text files up to 512 KiB each under the project root. Only explicitly chosen files appear in the reference picker. Each worker can also select a project reference. Mandoor revalidates paths on resolution.

In a multi-worker task, use **Cancel worker** to stop one instance and invalidate only its pending request. **Cancel task** stops all cancellable instances. Use **Need Input** for mock text, clarification, confirmation and single or multiple choice requests. Review simulated write approvals under **Need Approval**. Unknown prompts and authentication requests never accept credentials or an automatic approval. Cancel the affected simulation to release its slot.

Each queue shows one row per task. Use **Review request** to open a particular instance, including when several workers share the same role. The request shows its project, task, worker, agent, proposed action and time waiting. Text and selection drafts stay in this window while you switch pages. They disappear when the request closes, the session changes or the window closes. A draft never enters the journal. The text limit is 16 KiB.

If the connection drops during a reply, Mandoor checks the next runtime snapshot and tells you whether the request is open, closed or awaiting confirmation. It never resends an answer automatically. Check the task timeline before responding again.

In the project settings, **Simulation reply timeout** accepts a positive number of seconds. Leave it blank to wait indefinitely. New simulations use the value recorded at launch. The clock starts when each request appears and continues while Mandoor is closed. At the deadline the mock fails that worker, releases its slot and keeps dependent work on hold. A late reply is refused. Retrying a declined or expired request starts a new attempt with a new request ID. This setting never approves an action and does not affect Codex, quota holds, merge consent or release decisions.

## Launch checks

A review lists every prerequisite as **Passed**, **Failed** or **Unverified** with a reason. It covers the project folder, coordinator, each worker's settings and permissions, workspace conflicts and capacity. Codex runs add the executable, sign-in and model access. A failed check blocks the launch. Fix the listed items and review again. Mock Ask and Plan prompts run the same checks and show them only when something fails. Mandoor resolves the settings again at launch, so a change after the review still blocks it.

If the coordinator folder moves, Settings keeps the saved path and lets you browse to the new location. The old selection stays until the new folder passes validation. When a shared role or agent disappears, **Coordinator** and the project settings list the affected defaults and customized workers. Running sessions keep the settings they started with.

Use Tab and Shift+Tab to move through the sidebar, buttons and lists. Enter or Space activates the focused item. The focus ring appears only during keyboard use.

## Ask, Plan and Task

Use **Ask** for a mock answer about the assignment or **Plan** for simulated steps and checks. Both deny project writes even after recovery. Switching modes keeps your prompt and project. **Draft plan** and **Draft task** copy the previous result into a new editable prompt. If a plan lists work items, **Draft task** also fills in their roles, instructions, write scopes and order. Neither starts work. In **Task**, choose **Review task** and check the resolved assignments before choosing **Start task**.

The review counts assignments that still match the completed plan. Mandoor checks each proposed role, instruction, write scope and dependency against the original list. Reordering preserves a match when the dependencies still point to the same items. Changing a prerequisite changes the work that consumes its result. The timeline attributes those edits and new items to you. For unchanged items it names the plan, original item number and proposing worker. Your chosen agent and model are recorded separately.

### Files and images in the prompt

Type `@` to reference a file from the selected project. Keep typing to filter, use the arrow keys and press Enter to insert it or Escape to close the list. Hidden files, files ignored by Git and links are left out. Each worker receives the text of every referenced file, up to 512 KiB per file. Select a reference below the prompt to remove it.

Paste an image or copied files into the prompt, or choose **Attach file**. Mandoor keeps private copies in `attachments/` inside the app's data folder, up to 10 files of 10 MB each, and checks them again at launch. Old copies are removed when the runtime starts, a day after you add them and once no unfinished task needs them. Attachments never go to the coordinator or the history folder. The mock accepts attachments without reading them. Codex runs refuse them for now, so use `@` to send project text.

### Project Memory

Open **Projects → Memory** to save what later tasks should know: a decision, a constraint, a verified outcome or an open question. Add a reason and related project files if they help. On a finished task, **Remember a decision** opens the same form and links the note to that task.

When you write a new prompt, Mandoor looks for notes that share words or files with it and adds up to eight to each worker's context. The review lists them with their sources and warns when a related file has changed since the note was saved. Leave out a single note, or choose **Continue without memory**. Mock Ask and Plan start without a review.

Use the search field to find notes by words in the note, its reason or its files. **Use notes in new prompts for** leaves older notes out of new prompts after 30, 90 or 365 days. They stay listed until you forget them.

**Correct** replaces a note and **Forget** deletes it. Tasks that already used a note keep their copy. Notes stay in `memory/` in the app's private data, separate for dev and prod. They are never written to the project, the coordinator or the task history folder. Unregistering a project deletes its notes. Notes go into prompts, so do not save passwords or keys. Mandoor refuses a few well-known key formats, but it cannot recognize every secret.

### Questions before Plan and Task

If a brief leaves something open, the review asks about it. Mark a gap with `TBD`, `TBC` or `???`, or write the question on its own line. Related open questions from Project Memory appear as well. Write the answers and choose **Add answers to the brief**, then review the result. You can also start with questions open. Turn on **Save answers to Project Memory** to reuse them in later briefs. Mandoor looks for these marks only and does not judge whether a brief is complete.

### Agree on the result first

In New Task, **What must be true at the end** lists the results you expect. Give each one an owner, a check and, if you want, another worker who checks it after the owner. A Plan can propose them, and you can change them before the start. Questions in the brief can be marked **Required**. The review says **Ready to start**, **Need Input** or **Blocked**, with the first thing to fix. The task page then shows what the reviewer found for each result, and on which commit.

If a result is rejected, write what to correct and choose **Return for correction**. Mandoor lists who runs again: the owner and everyone who used its result. **Start the correction** begins the new attempts and keeps all other work. The simulation decides what a reviewer finds and runs no check.

### Parallel work and release decisions

In **Task**, open **Edit assignments** and choose what each worker **Waits for**. An empty list starts at once, so independent workers run in parallel within capacity. **Later** makes a worker wait for everything that would run beside it, and **Earlier** undoes that. Task details show which results each worker received. The timeline records changes in capacity and dependency waits. Filter by either the sender or the recipient, expand a start event and choose **View receiving worker** to follow the handoff. After a retry, the handoff names the attempt that supplied the result.

If a worker fails or is cancelled, only the work that waits for it is held. Everything else continues. Choose **Retry** to start a new attempt with the same reviewed settings, or cancel the held workers. **Choose another role** starts the same work with a different role that has the same write policy.

The mock scenario **Edit** shows how parallel file changes work. It needs a Git project with at least one commit and no submodules. Each Edit worker commits one line to `mandoor-simulation/` in its own worktree and branch. Mandoor merges finished work into `mandoor/<task>/combined`, and later workers start from that result. Your branch, staged files and uncommitted changes stay as they are. Uncommitted files are not part of the worktrees, and the review warns you about them.

Use **Write scope** to list the files and folders a worker may change, such as `src/api, docs`. An empty scope covers the whole project. The review warns when workers that run at the same time could change the same files. If a worker changes anything else, its work waits under **Need Approval** until you choose **Accept changes** or **Retry**.

To test every merge, set **Check after each merge** in the project settings, for example `cargo test`. The command runs in Mandoor's combined worktree with your account's access and stops after 10 minutes. Work that does not pass is left out of the combined branch until you retry it. Files that the command creates must be ignored by Git.

The check runs under its own supervisor. If the runtime stops, the supervisor keeps the original deadline and records the outcome under `runtime/checks/`. After restart, Mandoor waits for that check and verifies the combined revision before accepting it. An interrupted supervisor or an unreadable record blocks the merge. Preserve the record and inspect the worktree and running processes before starting new work. Checks should run in the foreground and avoid side effects outside the worktree.

The review also lists files that Git ignores, such as `.env` or installed dependencies, because the worktrees will not contain them. Mandoor never copies them.

Two Edit workers with the same role change the same file, so the second one conflicts. Choose **Retry** to repeat it on top of the combined result. When the task completes, Mandoor removes the combined worktrees and keeps the combined branch for you to merge or delete. Worktrees with uncommitted files or commits that were not combined stay on disk with the reason shown in task details.

Only one result per task can use the combined branch. When several results are ready, the selected worker shows **Running** and the others show **Queued**. Open the worker to see whose integration it is waiting for. The timeline records that wait and the subsequent selection.

**Dashboard** keeps a worker visible while its submitted changes need consent, are being combined or have failed verification. These stages can outlast the worker session and leave its slot available. A release decision appears separately under its project in **Overview** and in **Need Approval**. Project removal, a path change and the idle shutdown used for an update wait for these decisions.

For a final simulated review or test, deny writes and make it wait for every **Edit** worker, directly or through other items. Two checks can run together. Each gets the exact combined commit when it starts. Mandoor verifies the branch, commit and Git status before the check runs, periodically while it is open, after restarting and before accepting its result. A simulation verifies which revision was available. It does not inspect code like a real reviewer.

If verification fails, open the task and inspect the combined worktree. Mandoor lists the affected checks and closes their pending questions. Preserve any outside edits. Once the expected revision is clean, choose **Retry** on each failed check. A new question needs a new answer. Dependent work waits for verified results. The timeline shows the full commit at assignment and acceptance. The optional summary stores `review_commit` and `review_verified` for each check.

Choose **Review release** to see the task, candidate ID and, for Git work, the combined commit. You can use Tab and Enter to review and decide. Before accepting **Approve**, Mandoor checks that the combined worktree is still on its expected branch at the reviewed commit and that Git reports a clean checkout. If the check fails, inspect the worktree before trying again. You can still choose **Reject**. Neither decision publishes anything. Expand the decision in the timeline for the full candidate ID and, for new Git decisions, the commit ID. If you opted into task history, the YAML header also records them under `release`.

Task details end with a **Timeline**. **By phase** groups each worker's time into working, waiting and waiting for you. Work before and after a pause appears as one green segment. Select **By time** to see the actual sequence and compare workers on a shared clock. **Elapsed** measures the whole task. **Combined worker time** adds the time of all workers, including those running in parallel.

Filter the events by kind or worker, select a row for the exact date and source, or copy the loaded rows as text. The list follows incoming events at the bottom. Scroll up to pause and see how many events have arrived. **Jump to latest** resumes following. **Jump to first problem** includes older matches outside the current page. A reason that comes from a worker is a claim that Mandoor has not checked.

Expand a row to open that exact worker, pending request or combined commit. After a retry, reassignment or account switch, filter by either attempt and select **View replacement worker** on the new delegation. Switching **By phase** and **By time** preserves the filter. A closed request is read-only, even after retry. Its details show the recorded outcome, event and time. An approval has separate events for the decision and the worker’s confirmation. Older records without an outcome stay unclassified. **Back to timeline** or Escape returns to the same link without dropping answer drafts. **Larger text** increases the timeline to at least 150%. Only the bars scroll sideways. Time spent waiting for approval or for a merge check counts as waiting time. On the unfiltered timeline, gaps of five minutes or more show which worker states lasted through the gap. A quiet period alone does not mean a process failed.

Turn on **Release decision** to review the final result yourself. At least one worker must have **Deny** as its write policy and wait for every worker that can write. Set that policy for the role in the project settings. When all workers finish, the task moves to **Need Approval** and shows a candidate ID covering the prompt, attachments, resolved settings, every result and the combined commit. **Approve** or **Reject** applies to that candidate only, is final and publishes nothing. An enabled history folder receives the summary after your decision. All of this currently runs on the mock adapter.

### Worker specializations

A role can build on a broader one. List the relations in `coordinator.yaml`, next to the usual Markdown files in the workers folder:

```yaml
specializations:
  game-developer: {parent: developer}
  godot-developer: {parent: game-developer, files: [project.godot]}
```

Godot Developer then gets the instructions of Developer, Game Developer and its own file, in that order. Write restrictions of a broader role always apply. In a project, **Add specialization** creates a private one without changing the coordinator.

Choose **Target platforms** in the project settings to tell every worker where the result must run.

`files` names what identifies a module for that role. When a work item changes a folder with such a file, the review suggests the role and shows the file it found. Choose **Use** to take it, or start with the worker you assigned.

### Kill a task or worker

**May be off track** appears beside **Kill worker** when a running worker changes files outside its write scope. It names the files and stops nothing. No warning does not mean the work is correct.

**Cancel** ends work you no longer need. Use **Kill** when an agent goes off track and you do not trust its unfinished output. Choose **Kill task** in the task details or the **Running** list, or **Kill worker** on one worker, and confirm once. Open requests close without approval, a running merge check stops and the combined branch returns to its last good revision. Work that was already combined stays.

**Killed** means Mandoor confirmed that everything stopped. **Kill not confirmed** names what is in the way, keeps the slot and offers **Try the kill again**. Files of a killed worker stay in its worktree for you to inspect. Kill cannot undo actions that already ran.

Once the stop is confirmed you can save a reason, then write what the next attempt should do differently and choose **Review restart**. **Restart with corrections** starts a fresh session from the last combined revision with the original brief and your correction. It leaves out everything the killed attempt said and was allowed to do.

**View changes** lists the commits and files that the killed work left in its own worktree. **Discard changes** deletes them for good after one more confirmation. If a file changed after you looked, Mandoor keeps everything and asks you to look again.

If Mandoor itself stopped in the meantime, it ends the leftover process the next time it runs, but only after checking that it is the same process. So far this has been tested with simulated agents and CLI fixtures. Hermes Agent always shows **Kill not confirmed**, because its gateway can go on after Mandoor stops the client.

### Tell running workers something new

Open a running task and choose **Add Context** or **Steer**. Select the workers, write the text and add project files if needed. If the text names a worker or a file that somebody changes, Mandoor suggests recipients and says why. Nobody is selected until you choose them. **Review update** shows the exact message, and **Send update** delivers it before each worker's next step. The task lists who received it. A receipt that was lost in a restart is marked **Unconfirmed**, and Mandoor does not send the update twice.

**Pause** stops a worker or the whole task after the step that is running. **Resume** continues from there, unless somebody changed the worker's worktree in the meantime. Both work with the simulated agent only. Codex reports that it cannot receive updates during a run.

Choose **Replan** to change work that has not started. Edit its instructions, its write scope or whom it waits for, remove it, or use **Add work for** to add a worker. You can also add, change or remove results. Then choose **Review changes**. **Apply these changes** updates only the work listed there. Running and finished work stays as it is.

### Hear when a task needs you

On macOS, Mandoor plays a short sound when a task needs approval or input, fails, is interrupted or finishes. It also works while the window is closed, until you quit. Choose **Mute sounds** in the menu bar item to silence it. Use **Settings → Sounds** to turn it off, change the volume, try and choose each sound, or turn on a reminder every five minutes while something waits for you.

### Switch to another agent

If a worker stops before it finishes and has its own worktree, open its task and choose **Switch agent**. Pick an agent to see the finished commits, the next step, files that were never committed and the settings the new agent would use. **Continue from checkpoint** starts the new agent from the last commit, with the same role, write scope and dependencies. Uncommitted files stay in the old worktree. This works with simulated agents only. To try it, add a second profile with `adapter: mock` to the coordinator, choose the **Steps** scenario and allow writes.

## Claude Code and Hermes Agent

These integrations currently support **local previews only**. No task is created, no worker starts and no prompt is sent. A local preview also works without an installed CLI.

1. In **New Task**, select **Ask** or **Plan** and open **Edit assignments**. Use agent ID `claude` or `hermes`. A coordinator profile with the same ID takes precedence. A custom profile can also specify `adapter: claude` or `adapter: hermes`.
2. Review the prompt, resolved role, project context, references, permissions and model. Choose **Edit** to return. There is no launch button. A mixed preview containing mock workers keeps the whole group local. Keep live Codex requests separate.
3. For optional setup, select a coordinator and open **Settings → Claude Code** or **Settings → Hermes Agent**. Choose a trusted executable and optionally specify a model ID. **Check & save** reads the version and help output. It saves the path and preferences under `provider_clis` in this flavor's `settings.yaml`. Assignment, worker, project and agent profile models take precedence over the saved preference.
4. **Check sign-in** runs the selected CLI's own account status command. For Hermes, enter the provider ID before saving. Only the status is displayed. The CLI manages credentials. **Forget setup** removes Mandoor's preference and leaves the CLI signed in.
5. **Cancel check** stops an ongoing check. Leaving Settings also cancels pending checks. Each CLI command has a ten-second timeout. A cancelled or failed check preserves your last saved setup.

To check compatibility without saving anything or checking sign-in, run `mandoor --check-provider claude /absolute/path/to/claude` or `mandoor --check-provider hermes /absolute/path/to/hermes`. On Windows, use an absolute path to the native `.exe`. These checks identify supported command options. Model access, tool isolation, cancellation and recovery require separate execution tests.

## Codex CLI preview

The built-in agent ID `codex` is available when the coordinator has no profile with that ID. You can also supply a uniquely named profile with `adapter: codex` and an optional model. Executable paths stay in each flavor's local `settings.yaml`. The starter coordinator can remain unchanged.

1. Install a compatible native [Codex CLI](https://developers.openai.com/codex/cli/reference/) and sign in with `codex login`. Use the same user account as the desktop. The adapter does not forward shell API key variables.
2. Select your coordinator, then open **Settings → Codex CLI**. Check the absolute path to a trusted `codex` or `codex.exe` executable before choosing **Check & enable**. This runs a CLI version check and a local login check. The optional command `mandoor --check-codex /absolute/path/to/codex` performs those checks without enabling the adapter.
3. In **New Task**, select **Ask** or **Plan**, choose a project and role, open **Edit assignments**, and enter agent ID `codex`. Leave Model blank for inherited defaults. You can instead save a project or worker default. **Task** requires the mock adapter in this build.
4. Review the prompt and every worker's resolved context. **Send to Codex** authorizes sending the project name, role, instructions, references and prompt to the provider for each Codex worker. This consumes model quota. Exclude sensitive files and credentials. Login is checked again before disclosure. Model entitlement can still fail at execution.

The runtime launches [non-interactive Codex](https://developers.openai.com/codex/noninteractive/) with a temporary working directory, read-only sandbox, user configuration disabled, ephemeral sessions, and search, shell, hooks, plugins, apps and subagents disabled. The prompt travels through stdin. It cannot browse the project to fill gaps in the supplied context. Completed message events update the session. Raw stderr and reasoning are discarded. Interactive input, approvals, writes and automatic retries are unavailable in this adapter.

**Sessions** and the task details show process status and elapsed time since the last CLI event. A quiet worker stays active. Silence never triggers cancellation or retry. When the CLI reports token counts, Mandoor saves input, cached input and output counts per worker in the local journal. These counts measure usage for the turn. Mandoor does not estimate remaining quota from token counts.

A UI restart reconnects to the runtime. An abrupt runtime restart leaves dispatched Codex work **Interrupted**. **Verify stop & mark failed** checks for the previous process group on Unix or the previous PID on Windows before releasing the slot. This cannot recover the original answer. Windows uses [job objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) configured to stop their processes when the runtime closes. A queued worker can still start after restart if the reviewed executable matches. A changed or disabled executable blocks it. Native Windows and Linux testing is pending.

### Codex accounts

In **Settings → Codex CLI → Codex accounts**, register each existing Codex home directory with a unique local label. Set `CODEX_HOME` to that folder in your terminal for [Codex sign-in](https://developers.openai.com/codex/auth) and [`codex login status`](https://developers.openai.com/codex/cli/reference/). Check the intended login before sending. Credentials can be stored in a file or the system credential store. Different folder names alone do not verify that the provider identities are different. Mandoor never imports the credentials.

- **CLI default** inherits the desktop environment. For a named account, Mandoor sets `CODEX_HOME` only for that worker's CLI processes. Use **Check & enable CLI** beside the profile if the default login is unavailable. **Check sign-in** checks the login locally.
- Select an account in project settings, override it for individual roles, or choose one under **New Task → Edit assignments**. An explicit assignment takes precedence over the role and project defaults. Removing a profile from Settings leaves the CLI login and directory intact.
- When Codex explicitly reports exhausted quota, the affected attempt and queued workers on that profile appear in **Need Input**. They release their slots. Other profiles can continue. Open the task and choose **Review with …**, then **Switch & send to Codex** to authorize one new attempt. The old attempt remains in the timeline. Mandoor never rotates accounts automatically.

Account selection and quota recovery have been tested with simulated logins only. The real Ask and Plan used the CLI default.

## YAML configuration

Use **Settings → Validate & use folder** to save a coordinator selection. Mandoor writes `settings.yaml` under the platform's settings parent listed above, in either `Mandoor Dev/` or `Mandoor/`. If editing by hand, replace the example path with the absolute path on this computer. On Windows, use a single-quoted path such as `'C:\Dev\mandoor-coordinator'`.

```yaml
schema_version: 1
idle_warning_seconds: 120
# Optional. Omit this list when using only the CLI default.
codex_accounts:
  - label: Work
    home: /absolute/path/to/a/codex-home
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

An agent profile can list suggested models in YAML. The profile's `model` is its default. The optional `models` list contains distinct nonempty IDs in display order. Quote IDs that look like numbers.

```yaml
agents:
  - id: lab
    name: Local simulation
    adapter: mock
    model: simulation
    models: [fast-demo, review-demo]
```

Choose the agent ID and search the model list in project settings, worker customization or **New Task → Edit assignments**. Choose **Inherit** for the effective default or **Custom model ID** to enter an ID missing from the list. The same icon appears beside the selected model and its menu item. The chip icon marks a generic model. These suggestions come from the coordinator. Mandoor does not contact a provider to populate the list or guarantee access. Adapter capability details show which operations are available. Mandoor owns the worktrees. Native subagents and session forks are disabled.

Keep manifest paths relative to the checkout. Rules load in the order listed. Each `worker/*.md` defines a role. Store project-specific context and permissions in Project Settings. After editing YAML, use **Settings → Reload**. Check the files on disk with `cargo run --locked -- --check-config` for dev or `cargo run --locked --features production -- --check-config` for prod.

Mandoor checks each basename in order of preference, first `.yaml`, then `.yml`, then legacy `.json`. Fix an invalid file before reloading. Saving a legacy selection creates `settings.yaml` and preserves the old file. The app never rewrites a shared manifest. To migrate an old checkout, convert the manifest to YAML with the same fields and move the old file outside the checkout after validation.

## Local storage and verification

Each flavor uses a separate directory named after the app. Set `MANDOOR_DATA_DIR` to an absolute parent directory to isolate a test run. Keep the path short enough for the local socket. The runtime stores an event journal in `runtime/state.json`. It contains local task descriptions and resolved context, including referenced text. Do not include credentials or sensitive files. Mandoor never uploads this journal.

### Task history folder

History stays in the local journal by default. To also keep readable summaries, open a project and set **Task history folder**. The setting applies to tasks started after you save it. Each finished task becomes one Markdown file with YAML metadata. It contains the project name, worker roles, agents, models, outcomes, times, token counts and the task's timeline. New exports omit prompts, worker messages and results, resolved instructions, references, replies, project paths and provider session IDs. Older files may still contain prompts and results. Mandoor never rewrites them.

Choose an existing folder outside your projects, Mandoor's own data and the coordinator. Mandoor rejects any checkout that shares the coordinator's Git repository or one of its remotes. This check needs Git when both folders are in repositories.

If the folder belongs to its own Git repository, turn on **Commit summaries** to commit each new file there with your Git identity. Mandoor refuses a repository shared with any registered project. Each commit contains only the summary, so your other staged changes stay staged. Hooks and commit signing are skipped. Mandoor never pushes. If a commit fails, the file stays in place and the commit is retried.

If the folder is unavailable, the task result is unaffected. The project shows the error and Mandoor retries while the runtime is open and after the next start. Clearing the setting stops further summaries, including any still waiting. Existing files are never replaced or deleted.

### Recovery after a crash

At startup, Mandoor checks the journal version, checksum, event sequence and worker assignments before scheduling work. Journals of versions 1 to 3 upgrade to version 4 on the next write. After that, use a build that understands version 4. A journal from a newer Mandoor is left alone, and the message names the version that wrote it. If recovery stops, preserve the entire runtime directory, including hidden files, before restoring a known good backup. A staged file is never promoted automatically.

Open **Sessions** to see recovered workers and the last confirmed step. Pending questions and approvals retain their original IDs. If the runtime stopped between a simulated approval and its confirmation, the worker is marked **Interrupted** and holds its slot. Review the task before cancelling it. Resending the approval and resuming that worker are blocked. Ordinary disconnected mock workers can be resumed.

### When Mandoor cannot save

If the disk is full or the data folder cannot be written, the runtime keeps running. Results that agents already reported wait in memory, and Mandoor tries to save them about once a second. Until that works, the window shows the reason, no new work starts and every action is refused without changing anything, including **Cancel** and **Kill**. The task list keeps showing the last saved state. If the runtime stops before it can save, those results are lost and the affected external sessions come back as **Interrupted**.

If one worker reaches a state that Mandoor cannot record, only that worker stops and shows the reason. Other workers and projects continue.

### Runtime log

The runtime writes problems to `logs/runtime.log` in the data folder, one line each with its time in UTC. This includes crashes and failed saves. Prompts and answers are not logged. A log over 1 MB is set aside as `runtime.old.log` at the next start, and only one older file is kept.

Well-known key formats, such as GitHub, OpenAI, AWS, Google and Slack keys and private key blocks, are replaced with `[key removed]` in the log and in agent answers before they are saved. Other secrets are not recognized. Your own task descriptions, references and instructions are saved as you wrote them.

### After an update

The window and the runtime are separate processes, so they can come from different versions. A newer window replaces an older runtime as soon as that runtime has no open work. Until then it names the version to open to finish or cancel the work. An older window never stops a newer runtime.

Developers: `tests/formats.rs` fails when a command or a saved event is added, removed or renamed. Raise `PROTOCOL` in `src/runtime.rs` or `JOURNAL` in `src/journal.rs`, and keep a sample journal of the last version in `tests/fixtures/journals`. The test cannot see a changed field.

### Desktop verification

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --no-default-features --features production
cargo run --locked -- --smoke
```

The IPC test needs permission to bind a local socket. Set `MANDOOR_TEST_WINDOW=1` before running `cargo test --locked --test ipc -- --nocapture` to open GPUI with an isolated test project and ten workers. A second task in the same project exercises keyboard submission, rejection and approval through both queues. The test closes the window, restarts the runtime and checks the original seven outstanding requests. It also checks that a closed approval in the timeline has no reply buttons while a second approval for the same role stays open. The temporary repositories in the layout tests use local Git operations only.

To test blocked clients and mixed Git work independently, run `cargo test --locked --test ipc incomplete_clients` and `cargo test --locked --test worktrees mixed_queues`. The first leaves two local connections mid-request, sends an incomplete approval and verifies delivery after discarding two responses. The second runs 24 mock workers across two temporary repositories with four and five slots. It checks the starting branches, staged files, working files and all six integrated edits after the runtime restarts.

Run the five desktop IPC tests in sequence with `cargo test --locked --test ipc -- --ignored --test-threads=1`. Add `--features production` before `--test` for prod. The release test uses the keyboard to decide two tasks with matching descriptions through **Overview** and **Need Approval**. The timeline test uses a disposable Git project. It follows the retry from both worker filters and checks copying an older and a newer combined commit through a private test clipboard. It leaves the system clipboard and project checkout alone.

After packaging both flavors in the default target directory, run `cargo test --locked --test packages -- --ignored`. This starts the two packaged runtimes under one temporary data parent. The test sends replies with the wrong app identity, makes opposite decisions on matching request IDs and reopens both apps in reverse order. With both input and approval pending, the test also stops dev and answers the prod input while dev is offline. It checks the recovered request IDs, settings, task journals and Markdown histories.

For a manual screen reader check, use a disposable mock project. Assign two instances of the same role to Approval. Cancel one, then open each request from its expanded timeline row using the keyboard. Listen for the instance and event numbers. Check that only the open request offers Approve and Reject, and that Escape returns to the originating link. Repeat at the minimum window size with **Larger text** and both palettes. The automated macOS test checks button roles and focus in the accessibility tree. It cannot verify spoken output.

Run `cargo test --locked --test foundation reading_exercise` to verify the timeline contains the start times, wait reasons, failed attempt, replacement and result sources after restart. For the one-minute comprehension check, prepare a disposable mock project with three slots and four instances of one role. Set items 1 and 2 to **Complete** and **Fail**, respectively. Set item 3 to **Complete** and make it wait for 1. Set item 4 to **Complete** and make it wait for 2 and 3. When item 2 fails, choose **Retry**. The mock treats that failure as transient. Let the task finish.

Ask someone who did not watch the run to open only the timeline. Give them one minute to identify the initial parallel pair, the failed worker, its replacement and why item 4 waited. Compare the instance numbers they report with the delegation and handoff events. Repeat with a project limit of one to check whether they can distinguish a slot wait from a dependency. Record any answer that required the raw log.

For compile coverage, install the Rust target and run `cargo check --locked --no-default-features --all-targets --target TARGET` with and without `--features production`. Targets are `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-gnu`. Use the native desktop workflow to exercise GPUI and packaging.

## Worker policy and desktop checks

The optional coordinator YAML block below requires approval for simulated writes. The values are `allow`, `ask` and `deny`. Coordinator, project, worker and assignment rules combine by taking the most restrictive value. The mock backend never writes to project files. Only the latest UI review is actionable. Review again if another preview or a settings change invalidates it.

```yaml
policy:
  writes: ask
```

Run `cargo test --locked --test ipc forced_ui_exit -- --ignored --nocapture` on a native display. Repeat with `--features production` before `--test`. The test kills only its GPUI child and checks the same runtime after 22 seconds disconnected. It checks a separate CLI fixture process and mock requests. Run `cargo test --locked --test ipc desktop_keyboard -- --ignored --nocapture` to exercise selection, filtering, repeated roles, the edited Ask → Plan → Task flow and the CLI review screen. The IPC suite uses `rustc` to build a local stand-in from `tests/fixtures/codex.rs`. Worktree tests build `tests/fixtures/merge_check.rs` to verify quoted commands, termination of descendants and recovery during a running check. These tests never require a live provider account.

The separate `tests/live.rs` smoke test sends one synthetic Ask and one Plan through the local login. It consumes model quota. Only run it with explicit consent for both requests. Set `MANDOOR_LIVE_CODEX_CLI` to the approved absolute executable path for `cargo test --locked --test live -- --ignored --nocapture`. The regular suite and CI skip it.

## Settings → Updates

The desktop checks [GitHub Releases](https://docs.github.com/en/rest/releases/releases#list-releases) for [srctool/mandoor](https://github.com/srctool/mandoor/releases) in the background on opening the window. **Check for Updates** repeats the check. GitHub receives a public metadata request without project data or credentials. Network errors allow retry. Smoke runs use a local fixture. The newest published stable version with an uploaded asset for this flavor, OS and CPU wins. Example package names include `mandoor-dev-macos-arm64-v1.10.0.zip`, `mandoor-prod-windows-x86_64-v1.10.0.zip` and `mandoor-prod-linux-x86_64-v1.10.0.tar.gz`.

**Later** hides the sidebar reminder and keeps the offer in Settings. **View release** opens the release page. Only **Update Now** initiates an in-app download. This requires a macOS distribution build with the expected signing team compiled in, an uploaded asset with a SHA-256 digest, write access beside the installed app and the macOS verification tools including `xcrun stapler`. Ad hoc, Windows and Linux builds support release discovery only.

Mandoor checks the download size and digest, bundle ID, version, signing requirement, stapled ticket, Gatekeeper assessment and architecture. Outstanding workers and pending requests defer installation. After an idle check under the runtime lock, the installer exchanges the bundles atomically, retains the previous app in a hidden sibling directory named `.mandoor-update-*` and attempts to relaunch. A spawn error triggers rollback. A real signed upgrade still requires verification before distribution.

## macOS distribution

From a clean tagged checkout, run `scripts/release-macos.sh prod vX.Y.Z --check` to check an existing bundle's metadata without submission. Substitute `dev` to check the other flavor. The distribution command without `--check` requires `MANDOOR_SIGN_IDENTITY`, `MANDOOR_TEAM_ID` and a Keychain profile named by `MANDOOR_NOTARY_PROFILE`. It submits the app to Apple, validates the unpacked archive and leaves the ZIP in `target/distribution` for separate publication. See [Apple's notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow).
