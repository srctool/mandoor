# Mandoor

Mandoor is a cross-platform desktop app for coordinating coding agents, built with Rust and GPUI. Split work across roles, decide which workers can run in parallel and see which projects need your input.

[Run locally](#run-locally) · [First session](#first-session) · [Create a task](#ask-plan-and-task) · [Update running workers](#tell-running-workers-something-new) · [Read the timeline](#task-timeline)

![Dashboard in Network view showing six worker roles connected to Storefront, Orders API and Design System](docs/screenshots/worker-network.png)

*All screenshots show the macOS app running mock workers with sample project data.*

| Agent | What you can try |
| --- | --- |
| Mock | Simulate Ask, Plan and Task. Try approvals, input requests, failures, cancellation and recovery. The Edit scenario writes to isolated Git worktrees. |
| [Codex CLI](#codex-cli-preview) | Opt in to send reviewed, read-only Ask and Plan prompts. Both modes passed a live test with sample prompts on a macOS arm64 development build. Task is disabled. |
| [Claude Code and Hermes Agent](#claude-code-and-hermes-agent) | Check setup and preview Ask and Plan locally. Prompts stay on your computer. |

Check for releases in **Settings → Updates**. See the [development checkpoint](CHECKPOINT.md) and [roadmap](NEXT.md).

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
2. In Projects choose Add Project. Register the root once for a standalone repository, monorepo or parent with submodules. Under **Workers**, turn on the ones this project needs. A new project starts with none. Mandoor suggests up to five from the project's name, context and checked modules, and gives the reason for each. **Find a worker** filters the full list. Workers that the coordinator adds later stay off until you turn them on. Projects from earlier versions keep their current workers. Select a default role and leave the agent ID set to `mock`.
3. Use Workers & Capabilities to customize or duplicate a role, add context and references, or disable a role for this project. Apply the draft, then save the project. Clear Max Workers to restore the default of four. The global limit is twelve.
4. In New Task select Task. Search Worker roles and select one or more. Open Edit assignments and choose Add instance to repeat a role. Each instance has separate agent, model and instruction fields. Select Input, Approval, Pause, and Fail for four instances. Review the configuration and start the simulation. Open task details to answer requests, acknowledge failures or cancel work.
5. Close and reopen the window. The independent runtime continues active work. It exits after 20 seconds without clients when there are no unfinished instances. A waiting or interrupted simulation keeps a slot until it resumes, is cancelled or reaches a configured reply deadline.

![A new project with no workers turned on yet. Mandoor suggests QA because the project's name mentions it](docs/screenshots/project-workers.png)

Select **Default workers** with the searchable list in Projects. A hidden selection stays selected when filtering. Toggle a checkmark to remove it. Disabling a worker also removes the default assignment. **Add files** accepts multiple UTF-8 text files up to 512 KiB each under the project root. Only explicitly chosen files appear in the reference picker. Each worker can also select a project reference. Mandoor revalidates paths on resolution.

### Check a project

After registering a folder, select **Check project** in Projects or Project Settings. You can skip it. This local check looks for Flutter, Go, Rust and Node.js manifests. It lists the enabled workers that declare a matching requirement. Choose a module to see its evidence file and working directory. If multiple manifests share a directory, review the suggestions for each separately. **Copy command** copies a suggestion for Flutter, Go or Rust. Mandoor never executes it or counts it as verification.

**Check again** compares with the last complete check of the same saved folder in this window. An unreadable file or a previously visible module that is now excluded leaves that comparison point intact. Select **Review suggestions** to add a worker to the project form. Only **Save project** changes defaults. No worker starts and no provider gets the results.

![Project settings with separate Flutter and Go modules, matching workers and the suggested flutter test command in the mobile folder](docs/screenshots/check-project.png)

### Find workers that need you

In **Dashboard → Overview**, expand a project to see how many slots are in use and what each worker needs. Here, Storefront has one free slot. The Developer needs approval, the Tester has a question and the Reviewer is still running.

![Storefront expanded in the dashboard with three of four slots in use and a status beside each worker](docs/screenshots/project-overview.png)

Switch to **Network** to follow a role across projects. Select a role to expand it or a marker on a connection to inspect the work.

### Respond to a worker

In a multi-worker task, use **Cancel worker** to stop one instance and invalidate only its pending request. **Cancel task** stops all cancellable instances. Use **Need Input** for mock text, clarification, confirmation and single or multiple choice requests. Review simulated write approvals under **Need Approval**. Each one shows the purpose, the target, the expected effect, whether it can be undone, and whether it deletes something, uses the network or shares private data. These are statements of the agent. If it leaves one out, you see **Not stated by the agent**. **If you reject** names the work that stops. Unknown prompts and authentication requests never accept credentials or an automatic approval. Cancel the affected simulation to release its slot.

![A waiting approval with its purpose, target, expected effect, undo, deletion, network and private data lines. The network line says Not stated by the agent](docs/screenshots/approval.png)

![Task Details showing separate approval and input requests, with controls to cancel or kill one worker or the whole task](docs/screenshots/task-requests.png)

Each queue shows one row per task. Use **Review request** to open a particular instance, including when several workers share the same role. The request shows its project, task, worker, agent, proposed action and time waiting. Text and selection drafts stay in this window while you switch pages. They disappear when the request closes, the session changes or the window closes. A draft never enters the journal. The text limit is 16 KiB.

If the connection drops during a reply, Mandoor checks the next runtime snapshot and tells you whether the request is open, closed or awaiting confirmation. It never resends an answer automatically. Check the task timeline before responding again.

In the project settings, **Simulation reply timeout** accepts a positive number of seconds. Leave it blank to wait indefinitely. New simulations use the value recorded at launch. The clock starts when each request appears and continues while Mandoor is closed. At the deadline the mock fails that worker, releases its slot and keeps dependent work on hold. A late reply is refused. Retrying a declined or expired request starts a new attempt with a new request ID. This setting never approves an action and does not affect Codex, quota holds, merge consent or release decisions.

## Launch checks

A review lists every prerequisite as **Passed**, **Failed** or **Unverified** with a reason. It covers the project folder, coordinator, each worker's settings and permissions, workspace conflicts and capacity. Codex runs add the executable, sign-in and model access. A failed check blocks the launch. Fix the listed items and review again. Mock Ask and Plan prompts run the same checks and show them only when something fails. Mandoor resolves the settings again at launch, so a change after the review still blocks it.

Start uses the exact reviewed draft. Check again after editing a result, changing a reference, switching workers or updating a recalled note. Reconfirming the same note against a new file version also requires review, even if the text is unchanged. A new Git base blocks a reviewed edit until you check again.

If the coordinator folder moves, Settings keeps the saved path and lets you browse to the new location. The old selection stays until the new folder passes validation. When a shared role or agent disappears, **Coordinator** and the project settings list the affected defaults and customized workers. Running sessions keep the settings they started with.

Use Tab and Shift+Tab to move through the sidebar, buttons and lists. Enter or Space activates the focused item. The focus ring appears only during keyboard use.

## Ask, Plan and Task

The mode selector offers a suggestion for some English and Indonesian opening words. For example, “Bagaimana” suggests **Ask** and “Rencanakan” suggests **Plan**. You choose the mode. Review identifies simulation, live Codex or a local preview. Task Details shows which type of run started. Closing the window leaves the runtime active. Live requests can continue using quota until they finish or you select **Cancel task**.

Use **Ask** for a mock answer about the assignment or **Plan** for simulated steps and checks. Both deny project writes even after recovery. Switching modes keeps your prompt and project. **Draft plan** and **Draft task** copy the previous result into a new editable prompt. If a plan lists work items, **Draft task** also fills in their roles, instructions, write scopes and order. Neither starts work. In **Task**, choose **Review task** and check the resolved assignments before choosing **Start task**.

For example, a CSV export should include every matching order exactly once. Under **What must be true at the end**, assign the result to the Developer and ask the Tester to compare order IDs across two pages of filtered results.

![New Task with Developer, Reviewer and Tester selected and a check for duplicate or missing orders](docs/screenshots/new-task.png)

The review counts assignments that still match the completed plan. Mandoor checks each proposed role, instruction, write scope and dependency against the original list. Reordering preserves a match when the dependencies still point to the same items. Changing a prerequisite changes the work that consumes its result. The timeline attributes those edits and new items to you. For unchanged items it names the plan, original item number and proposing worker. Your chosen agent and model are recorded separately.

### Check the first group of workers

**Review task** starts with **Before you start**. It names the expected result, the files that may change, what leaves this computer, the known usage, the decisions you will be asked for and how to stop. The line of counts at the top stays visible as you scroll. **If started now** lists the workers that fit and explains each wait. Free slots can change before you start. Search by role, assignment instructions, path or resource. **Show all** restores the cards. Starting always uses the whole reviewed plan.

![Task review that starts with the result, file changes, what leaves the computer, usage, your decisions and how to stop](docs/screenshots/before-you-start.png)

Choose **Edit** to change a worker or narrow its write scope. If two simulated writers can change the same path, pick which one goes first. The suggestion compares declared paths, including parent directories. An empty write scope covers the project. Review the new order to see what can still run together.

Each assignment also says what it is **Needed for**, such as a result it owns or checks. Mandoor proposes a smaller team when no listed result needs a worker, or when two simulated writers with the same settings work on the same files one after the other. Combining them keeps both instructions, files and dependencies. An author never becomes the checker of the same result, and workers with a different agent, model or account stay separate. For an Ask with several workers, you can keep just one. Nothing changes until you choose a proposal. **Keep this team** hides it. The proposal reads only the draft, so add a result when a task needs work that no result mentions.

Choose **Check again** to refresh the checks and see which assignments, context or permissions changed since the last successful review. If you edit the draft or switch projects while a review is running, Mandoor drops the old report. Nothing starts until you choose **Start task**. A required question stays open even if you delete its line. Answer it in the brief or mark it optional.

A failed worker check links to the affected assignment. For example, **Item 2 · Edit agent** expands the assignments and focuses that worker. **Open Codex settings** lets you inspect the CLI configuration. Opening settings never runs a sign-in check. Choose **Return to draft** and review the current inputs. **Check again** only refreshes the preview, even in Ask or Plan.

For a blocked task, use **Answer required question** or **Add check for result** to focus the missing input. Open **Project settings** from the report to correct project defaults. For a missing project folder or Git worktree, choose **Edit working directory**. Save or discard the project changes to return to the draft, then review again.

![Review of a simulated order export with three assignments, four free slots and two workers waiting for dependencies](docs/screenshots/task-capacity.png)

### Find past work

**All Tasks** has a search field. Type a project, words from the brief, a role, the ID of a task or attempt such as `#4200`, or at least seven characters of a recorded commit. Every word must match, and words about an attempt must match the same attempt. Matching attempts are listed under their task with the reason. **Open attempt** goes to its card, also if a retry replaced it. For a single number, **Open event** looks for that journal event and opens its row in the timeline. Each expanded timeline row shows its event ID. The search reads local state only and works without a Git history export.

### Compare two runs

Once no work of a task is left, **Compare runs** in Task Details lists the other ended runs of the same project. Choose one to see the changed inputs first: brief, execution, workflow, base revision, required results, check, order, limits, files, notes and each assignment with its instructions. Results, time and reported tokens follow. **Look closer** links open checks, replaced attempts and the longest waits of both runs to the worker behind them.

Differences in time and tokens appear only if both runs finished with the same brief, base, checks and mode. Otherwise the page says what differs. An attempt without a token report is named and never counted as zero. Simulated numbers say nothing about a live agent.

### See how workers did

**Workers → Show performance** sums up to 100 ended tasks by role, agent, model, mode and workflow, for all projects or one. A task counts under the preset its plan started from, even if you edited that plan. Tasks from earlier versions show no workflow. Each card shows the number of attempts, the average time spent working, waiting and waiting for you, results that passed their first independent check, results verified at the end, failures, replaced attempts and reported tokens. Simulated and live work never share a card. Tasks differ in difficulty, so the page does not rank agents, and it marks fewer than five attempts as a small sample.

### Keep work for later

A task can turn up a bug, an optimization or technical debt that is outside its brief. Choose **Save for later** on the worker that showed it, or add an item under **Projects → Follow-ups**. Describe what you noticed and, if you can, its impact, the affected part and a check that would prove it is done. The task, attempt and commit are added for you. If an open item already describes the same thing, choose **Add this attempt here** instead of saving a copy.

![Follow-ups of a sample project with one bug, the attempt and commit that showed it, and buttons to draft a task or mark it as done](docs/screenshots/follow-ups.png)

**Draft task** saves one draft with the description, its sources and the check, and opens it in New Task. Assign workers and review it as usual. Choosing it again opens the newest version of the same draft, or its task once that started. If the editor holds unsaved work, Mandoor asks before replacing it. The original task and its results never change.

Items stay on this computer in `followups/` of the private data, separately for dev and prod. Workers cannot add items themselves yet, and Mandoor never posts one to an issue tracker. Report security problems privately to your coordinator instead of saving them here. For a mistake in the task's own result, use **Return for correction**.

### Limit the tokens of a task

Every review shows the size of each request in bytes, its largest part and the total. Text that several workers receive counts once for each of them. The simulation counts four bytes as one token. For Codex, Claude Code and Hermes Agent the tokens are **unknown**, because their own counters are not available before sending. Attachments are not measured.

Set a **Token budget** for a simulated task to share one limit between its workers. A project can prefill it in **Project settings**. Each start reserves the size of its request and 400 tokens for the answer. The report of the worker replaces that reservation once. If the next worker does not fit, it waits for running work to report. When only a higher budget would help, the task moves to **Need Approval** and offers the smallest sufficient amount. Work that you stop, or that crashes, never reports. Its tokens stay reserved and Task Details names them, because a missing report is not zero.

Retries and handoffs are new starts. Task Details shows how much of the reported use belongs to attempts that they replaced. **Review session** lists the input, cached input and output of every attempt and names the ones without a report. Mandoor has no price list, so it shows no cost.

The budget is a planning limit. It never stops running work, and a report can exceed its reservation. Task Details then shows how much is over the budget. You cannot start a task with a budget if the token count of one of its agents is unknown.

### Save and reopen a task draft

In **New Task → Task**, choose **Save draft** while assignments or answers are still open. **Saved drafts** lists versions for the selected project and flavor. Choose **Open draft** to restore a version. Confirm before replacing existing edits. Reopening checks the project, worker instructions, references, memory, module evidence and attachments. When a manifest changes, simulate the workflow again before review.

Use **Save new version** after edits. Each saved version requires a fresh review and starts at most one task. If the connection drops, Mandoor checks the recorded task on reconnect. After reopening the app, choose **Saved drafts → Open task**. **Run again** opens the earlier plan so you can save and review a new version.

Drafts are private YAML files inside the flavor data folder. Attached copies stay available while referenced. Unregistering the project removes its saved draft files. The local journal retains version metadata and task history. Keep credentials out of prompts.

### Preview a workflow

With a coordinator that declares workflows, open **New Task → Task**, select a project and describe the job. Choose **Simulate workflow**. A matching keyword highlights a suggestion. Select any preset to see the roles, evidence, write restrictions, dependencies and groups that can work together. The project worker limit still applies to each group.

For a manual or edited Task, choose **Simulate workflow → Rehearse current draft**. The preview groups items by dependency and available slots. It assumes each group finishes and capacity returns. Select **Try one slot**, mark one item unavailable or simulate a failure after it starts. An unavailable item uses no attempts. A failed item uses one and holds dependent work. Other items can continue. **Reset trial** clears the experiment. Rehearsal never starts a worker, runs a check, reserves capacity or changes the draft. Review the actual task before starting.

In **Edit assignments**, enter comma-separated **Exclusive resources** such as `emulator-1, test-db`. A workflow item accepts the YAML field `exclusive: [emulator-1, test-db]`. Use the same lowercase ID in each project for the same resource. Separate devices can use distinct IDs. The mock scheduler reserves all requested IDs and a slot together. The queue names the worker blocking it. An interrupted owner keeps its reservations until it finishes or you confirm a stop. Rehearsal uses a snapshot and reserves nothing. Reservations only coordinate this flavor's runtime.

A project can set an **Autonomy limit**, and a task can choose a lower level in **New Task**. The review shows the level and what still needs you. Without a limit, Mandoor works as before at level 3.

| Level | Effect |
| --- | --- |
| 0 · Observe | Only Ask can start. |
| 1 · Propose | Ask and Plan can start. |
| 2 · Assisted | Every start of a work item waits in **Need Approval**. Open the task and select **Approve start**. |
| 3 · Supervised | Reviewed work starts by itself. Requests, limits, files outside the scope and releases wait for you. |
| 4 · Autonomous | Like level 3, and work that fails the project check runs again within the attempt limit. |

Your own retry, handoff or correction also approves that start. A later project setting does not change a task that already started. A level never adds a permission.

Level 4 needs the project limit, the choice in the task and a **Task attempt limit**. The next attempt receives the output of the failed check. If two attempts in a row fail in the same way on the same revision and inputs, the next one waits in **Need Input**. Open it to compare both failures. Use **Steer** or **Replan** to correct the work, **Resume** to try again or cancel the item. Other work goes on. A check that was stopped or ran out of time is never repeated by itself. A reviewer's rejection still needs **Return for correction**.

![Task details of an autonomous task with QA failed twice in the same way, both failed attempts, and the Resume and Cancel this item buttons](docs/screenshots/repeated-failure.png)

Name a file that does not exist yet under **Planned inputs**, such as `docs/api.yaml`. An earlier item that this one waits for must have the path in its write scope. Otherwise Mandoor names the item and blocks the launch. The review warns if nobody checks the work that creates the file. The item starts only after the combined result contains it. For a file that already exists, use a reference. A workflow item accepts the YAML field `planned: [docs/api.yaml]`, and a Plan can propose the same.

The optional **Task attempt limit** accepts 1–100. Every start uses one attempt, including retries, corrections and replacement sessions. Waiting and reconnecting use none. The preview warns if the plan needs more starts than the allowance. At the limit, active workers can finish. Open **Need Approval → Review attempt limit** to approve one more start for that task. The count survives restart. **Max Workers** still controls simultaneous work per project.

**Keep current plan** closes the preview. **Use this plan** or **Replace assignments and results** copies it into the editor. Check the instructions, owners, scopes, results and reviewers. Review and launch remain separate. Changing a selected manifest or the coordinator resources before launch requires a fresh simulation.

![Mandoor shows ten preset choices, the suggested New Feature workflow, and evidence from the Flutter and Go modules of a synthetic project](docs/screenshots/workflow-preview.png)

The local starter checkout includes ten workflows and nine skills. New Feature checks for one Flutter SDK dependency and one Go module. If both are present it proposes a shared contract before the client, service and test design. When more than one module matches, choose the Flutter and Go folders for this draft. Only the selected manifests determine scope and package skills. Review the paths in the preview. Choosing the preset again clears those choices. A package declaration selects the relevant state management skill. Keywords such as `performance` and `localization` add optional checks. An older coordinator without resources keeps manual planning.

In **Task**, enter a **Shared output ID** on a result, save it, then choose the workers that use it. A workflow can add the field to a result under `plan.results`.

```yaml
- text: Pagination contract
  check: Verify cursor order on two pages
  owner: api
  verifier: review
  output: {id: pagination, consumers: [app, export]}
```

Use the work item IDs in your plan. Give `review` a direct dependency on `api` and both recipients a direct dependency on `review`. The mock records the producer attempt as the version when a recipient starts. A worker that only waits for this check receives no handoff from it. **Replan** lists affected results before replacement. A running recipient must finish or stop first. Queued recipients wait for the replacement check. Each independent check still waits for its own author, even if an intermediate item kept its earlier result.

If a simulated edit is blocked from merging or waiting for scope approval, **Review replacement** shows which files and commit will remain in its old worktree. Confirm **Replace and repeat checks** to let the replacement use the updated contract in a fresh worktree. The old approval expires. Check the new changes separately. An edit already merged into the combined branch requires a new task.

The two commands below validate and simulate without selecting a coordinator, starting a session, calling a provider or creating a worktree. The CLI uses mock defaults. The desktop also checks your project's worker settings. Omit `new-feature` for keyword matching. To select among several matches, append `--flutter apps/mobile --go services/api` using project-relative directories. Use `.` for the project root. The CLI lists matching directories when a choice is needed.

Custom YAML workflows also support `requires: [rust, node]` with `module: rust` or `module: node` on each relevant item. The corresponding CLI flags are `--rust` and `--node`. A Rust package needs a named `[package]` in `Cargo.toml`. A virtual workspace alone does not qualify. Node.js requires a named `package.json`. Top-level dependency names can select package skills. Mandoor does not run install scripts or infer the language, installed versions or test results from a package declaration.

```sh
mandoor --check-coordinator ../mandoor-coordinator
echo 'Add login to a Flutter app with a Go backend.' | mandoor --simulate-workflow ../mandoor-coordinator ../mandoor-coordinator/tests/modules new-feature
```

Run the starter acceptance test with `MANDOOR_TEST_COORDINATOR=../mandoor-coordinator cargo test --locked --offline --test workflows starter_coordinator_simulates -- --ignored`. Set `MANDOOR_TEST_WINDOW=1` to include the desktop keyboard check in a debug build. This test copies the example manifests and runs the mock only.

The workflow preview shows the size of each worker's instructions and references, including assigned results. Review adds recalled memory and shows the final byte count. Project settings, role overrides and assignments can name the same file. Its text appears once, at its first reference. If the total exceeds 1 MiB, shorten the instructions or remove optional references before starting. Expand **Show context sources** for an item to see which rules, role instructions, project files, task text and notes contributed. Repeated files add zero bytes. A workflow skill is identified when its original text is intact. Review any stale notes before continuing. This count covers the resolved UTF-8 context. Attachments, the task brief and model token limits are separate.

### Files and images in the prompt

Type `@` to reference a file from the selected project. Keep typing to filter, use the arrow keys and press Enter to insert it or Escape to close the list. Hidden files, files ignored by Git and links are left out. Each worker receives the text of every referenced file, up to 512 KiB per file. Select a reference below the prompt to remove it.

Paste an image or copied files into the prompt, or choose **Attach file**. Mandoor keeps private copies in `attachments/` inside the app's data folder, up to 10 files of 10 MB each, and checks them again at launch. Old copies are removed when the runtime starts, a day after you add them and once no unfinished task needs them. Attachments never go to the coordinator or the history folder. The mock accepts attachments without reading them. Codex runs refuse them for now, so use `@` to send project text.

### Project Memory

Open **Projects → Memory** to save what later tasks should know: a decision, a constraint, a verified outcome or an open question. Add a reason and related project files if they help. On a finished task, **Remember a decision** opens the same form and links the note to that task. **Draft a note from the result** fills the form with the brief and the recorded results, and nothing is saved until you confirm it. It starts as a verified outcome only if every result passed an independent check. A note from a task with Git work also shows the combined commit.

When you write a new prompt, Mandoor looks for notes that share words or files with it and adds up to eight to each worker's context. The review lists them with their sources and warns when a related file has changed since the note was saved. Leave out a single note, or choose **Continue without memory**. Mock Ask and Plan start without a review.

![Task review showing the CSV export check and three Project Memory notes that can be left out individually](docs/screenshots/task-review.png)

Use the search field to find notes by words in the note, its reason or its files. **Use notes in new prompts for** leaves older notes out of new prompts after 30, 90 or 365 days. They stay listed until you forget them.

**Correct** replaces a note and **Forget** deletes it. Tasks that already used a note keep their copy. Notes stay in `memory/` in the app's private data, separate for dev and prod. They are never written to the project, the coordinator or the task history folder. Unregistering a project deletes its notes. Notes go into prompts, so do not save passwords or keys. Mandoor refuses a few well-known key formats, but it cannot recognize every secret.

### Questions before Plan and Task

If a brief leaves something open, the review asks about it. Mark a gap with `TBD`, `TBC` or `???`, or write the question on its own line. Related open questions from Project Memory appear as well. Write the answers and choose **Add answers to the brief**, then review the result. You can also start with questions open. Turn on **Save answers to Project Memory** to reuse them in later briefs. The review also compares explicit fields in the brief and recalled decisions or constraints. For example, a brief containing `Pagination: all matching orders` and a saved decision containing `Pagination: current page` raise one question for all assigned workers. Review the sources and answer once in the brief. This leaves the original note intact. Mandoor also compares the recalled notes with one another. It recognizes fields such as `Pagination = current page` and opposite instructions such as `Must include archived orders` and `Never include archived orders`. It compares the same action literally and skips fenced code. Free-form contradictions can still go undetected.

If the instructions of one worker name a different value than the brief or a saved note, the review asks once. Each option shows whose instructions it would change. **Use … for everyone** puts the answer in the brief and replaces that value in those instructions. **Keep an exception** leaves them and names the exception in the brief, so every worker sees it. If you type your own answer and an instruction still says something else, the launch checks warn you. Workers may have different values when neither the brief nor a note sets one. Mandoor compares `Field: value` lines and rules such as `Must …` or `Never …`. It does not interpret other text.

### Agree on the result first

In New Task, **What must be true at the end** lists the results you expect. Give each one an owner, a check and, if you want, another worker who checks it after the owner. A Plan can propose them, and you can change them before the start. Questions in the brief can be marked **Required**. The review says **Ready to start**, **Need Input** or **Blocked**, with the first thing to fix. The task page then shows what the reviewer found for each result, and on which commit.

If a result is rejected, write what to correct and choose **Return for correction**. Mandoor lists who runs again: the owner and everyone who used its result. **Start the correction** begins the new attempts and keeps all other work. The simulation decides what a reviewer finds and runs no check.

### Parallel work and release decisions

In **Task**, open **Edit assignments** and choose what each worker **Waits for**. An empty list starts at once, so independent workers run in parallel within capacity. **Later** makes a worker wait for everything that would run beside it, and **Earlier** undoes that. Task details show which results each worker received. The timeline records changes in capacity and dependency waits. Filter by either the sender or the recipient, expand a start event and choose **View receiving worker** to follow the handoff. After a retry, the handoff names the attempt that supplied the result.

If a worker fails or is cancelled, only the work that waits for it is held. Everything else continues. Choose **Retry** to start a new attempt with the same reviewed settings, or cancel the held workers. **Choose another role** starts the same work with a different role that has the same write policy.

The mock scenario **Edit** shows how parallel file changes work. It needs a Git project with at least one commit and no submodules. Each Edit worker commits one line to `mandoor-simulation/` in its own worktree and branch. Mandoor merges finished work into `mandoor/<task>/combined`, and later workers start from that result. Your branch, staged files and uncommitted changes stay as they are. Uncommitted files are not part of the worktrees, and the review warns you about them.

Use **Write scope** to list the files and folders a worker may change, such as `src/api, docs`. An empty scope covers the whole project. The review warns when workers that run at the same time could change the same files. If a worker changes anything else, its work waits under **Need Approval** until you choose **Accept changes** or **Retry**.

To test every merge, set **Check after each merge** in the project settings, for example `cargo test`. The command runs in Mandoor's combined worktree with your account's access and stops after 10 minutes. Work that does not pass is left out of the combined branch until you retry it. Files that the command creates must be ignored by Git.

A failed check shows **Compare with base** next to the work in Task Details. Choose **Run on base** to run the same command on the commit that the task started from. It uses a new folder that is deleted afterwards, has the same limit of 10 minutes and can be stopped. Nothing runs before you choose it, and other merges of the task wait for it. All failed checks of a task share up to five runs. You get one of three results:

- **Failed only on candidate.** The base passes, so the combined work likely causes the failure.
- **Same failure on both.** Exit code and last lines are equal, apart from durations, addresses and process numbers. The work still stays out until the check passes.
- **Inconclusive.** The base fails in another way, runs differ, a run did not end by itself, or the work also changes tests, `package.json`, a `Makefile` or a `justfile`. Mandoor recognizes tests by `test` or `spec` in the path. Tests inside other source files are not detected, so read both outputs before you decide.

The check runs under its own supervisor. If the runtime stops, the supervisor keeps the original deadline and records the outcome under `runtime/checks/`. After restart, Mandoor waits for that check and verifies the combined revision before accepting it. An interrupted supervisor or an unreadable record blocks the merge. Preserve the record and inspect the worktree and running processes before starting new work. Checks should run in the foreground and avoid side effects outside the worktree.

The review also lists files that Git ignores, such as `.env` or installed dependencies, because the worktrees will not contain them. Mandoor never copies them.

Two Edit workers with the same role change the same file, so the second one conflicts. Choose **Retry** to repeat it on top of the combined result. When the task completes, Mandoor removes the combined worktrees and keeps the combined branch for you to merge or delete. Worktrees with uncommitted files or commits that were not combined stay on disk with the reason shown in task details.

Only one result per task can use the combined branch. When several results are ready, the selected worker shows **Running** and the others show **Queued**. Open the worker to see whose integration it is waiting for. The timeline records that wait and the subsequent selection.

**Dashboard** keeps a worker visible while its submitted changes need consent, are being combined or have failed verification. These stages can outlast the worker session and leave its slot available. A release decision appears separately under its project in **Overview** and in **Need Approval**. Project removal, a path change and the idle shutdown used for an update wait for these decisions.

For a final simulated review or test, deny writes and make it wait for every **Edit** worker, directly or through other items. Two checks can run together. Each gets the exact combined commit when it starts. Mandoor verifies the branch, commit and Git status before the check runs, periodically while it is open, after restarting and before accepting its result. A simulation verifies which revision was available. It does not inspect code like a real reviewer.

If verification fails, open the task and inspect the combined worktree. Mandoor lists the affected checks and closes their pending questions. Preserve any outside edits. Once the expected revision is clean, choose **Retry** on each failed check. A new question needs a new answer. Dependent work waits for verified results. The timeline shows the full commit at assignment and acceptance. The optional summary stores `review_commit` and `review_verified` for each check.

Turn on **Release decision** to review the final result yourself. At least one worker must have **Deny** as its write policy and wait for every worker that can write. Set that policy for the role in the project settings. When all workers finish, the task moves to **Need Approval** and shows a candidate ID covering the prompt, attachments, resolved settings, every result and the combined commit. **Approve** or **Reject** applies to that candidate only, is final and publishes nothing. An enabled history folder receives the summary after your decision. All of this currently runs on the mock adapter.

If a later edit changes the combined commit after a result passed, the old finding stays visible. **Approve** is unavailable until every assigned independent check passes on the current version. While release is pending, choose **Check latest revision** on the affected read-only worker to repeat its simulation. A different final reviewer cannot substitute for that check. You can still reject the candidate.

Choose **Review release** to see the task, candidate ID and, for Git work, the combined commit. You can use Tab and Enter to review and decide. Before accepting **Approve**, Mandoor checks that the combined worktree is still on its expected branch at the reviewed commit and that Git reports a clean checkout. If the check fails, inspect the worktree before trying again. You can still choose **Reject**. Neither decision publishes anything. Expand the decision in the timeline for the full candidate ID and, for new Git decisions, the commit ID. If you opted into task history, the YAML header also records them under `release`.

### Review a session

Open **Task Details → Review session** to see unfinished assignments, what blocks them, recent decisions and recorded Git revisions. The counts use the current attempt for each assignment. The timeline keeps the earlier attempts. Opening the summary leaves checkpoints and release decisions untouched.

When work ends, **Result** comes first. It counts the verified results, names the others and shows the branch, revision and changed files. Your own files stay unchanged. **Copy** gives you the Git commands for three steps. **Try it** opens the result in a folder next to the project. **Keep it** merges the branch into the one you have open, so commit or stash your own changes first. **Undo the merge** takes that merge back directly afterwards, before you commit or push. Mandoor runs none of them. It cannot start a preview yet, and it never pushes, packages or publishes a result. Your repository's own hooks can run with these commands. While a release decision is open or rejected, only **Try it** is offered.

The checks under **What must be true at the end** put gaps first. Compare each requested check with the observed result, verifier, attempt and revision. An owner's report alone does not count as an independent pass. Below each open result you see who moves it now and why that work waits. **Needs you** marks a result that only your decision can move. Select the line to open the worker. Mock findings are simulated. A commit review and approval to release are separate decisions.

For a Git task, choose **Compare recorded commits** to read the changes between the recorded base and combined revisions. Your current checkout and staged edits are excluded. A file is grouped under an attempt only when the recorded path and final contents match a single contributor. Shared or uncertain changes appear separately. Missing commits and oversized output are reported. The local preview accepts up to 128 KiB of file names and a 256 KiB UTF-8 patch.

![Task Details with two finished assignments, a pending release and a read-only diff attributed to the QA worker](docs/screenshots/session-summary.png)

### Task timeline

Task details end with a **Timeline**. **By phase** groups each worker's time into working, waiting and waiting for you. Work before and after a pause appears as one green segment. Select **By time** to see the actual sequence and compare workers on a shared clock. **Elapsed** measures the whole task. **Combined worker time** adds the time of all workers, including those running in parallel.

In this example the Developer and UI/UX Designer work together for the first five seconds. When both finish, the Reviewer and Tester start in parallel. The task takes about ten seconds even though the four workers log about twenty seconds of work.

![Timeline in By time view showing two pairs of workers running in sequence and the handoff events below](docs/screenshots/task-timeline.png)

Filter the events by kind or worker, select a row for the exact date and source, or copy the loaded rows as text. The list follows incoming events at the bottom. Scroll up to pause and see how many events have arrived. **Jump to latest** resumes following. **Jump to first problem** includes older matches outside the current page. A reason that comes from a worker is a claim that Mandoor has not checked.

Expand a row to open that exact worker, pending request or combined commit. After a retry, reassignment or account switch, filter by either attempt and select **View replacement worker** on the new delegation. Switching **By phase** and **By time** preserves the filter. A closed request is read-only, even after retry. Its details show the recorded outcome, event and time. An approval has separate events for the decision and the worker’s confirmation. Older records without an outcome stay unclassified. **Back to timeline** or Escape returns to the same link without dropping answer drafts. **Larger text** increases the timeline to at least 150%. Only the bars scroll sideways. Time spent waiting for approval or for a merge check counts as waiting time. On the unfiltered timeline, gaps of five minutes or more show which worker states lasted through the gap. A quiet period alone does not mean a process failed.

### Worker specializations

A role can build on a broader one. List the relations in `coordinator.yaml`, next to the usual Markdown files in the workers folder:

```yaml
specializations:
  game-developer: {parent: developer}
  godot-developer: {parent: game-developer, files: [project.godot]}
```

Godot Developer then gets the instructions of Developer, Game Developer and its own file, in that order. Write restrictions of a broader role always apply. In a project, **Add specialization** creates a private one without changing the coordinator. When you change a worker, **What this changes** shows its old and new path, the rules it gains or loses, its write access and the workers below it. Nothing applies until you save, and work that already started keeps its settings.

**Customize** also shows the earlier versions of a role in this project, with the time and the fields you changed. **Compare with editor** marks the changed lines, resolves both versions with today's settings and names the broader roles that changed since and the roles that follow this one. It also names rules of the coordinator that changed since that save, if the save is from v0.155 or later. **Show inherited rules** lists the rules both versions get from the coordinator and from broader roles today. **Restore as draft** only fills the editor. Apply it and save the project to use it, which adds a new version. Running workers and earlier tasks keep their settings.

Choose **Target platforms** in the project settings to tell every worker where the result must run.

`files` names what identifies a module for that role. When a work item changes a folder with such a file, the review suggests the role and shows the file it found. Choose **Use** to take it, or start with the worker you assigned.

### Kill a task or worker

**May be off track** appears beside **Kill worker** when a running worker changes files outside its write scope. It names the files and stops nothing. No warning does not mean the work is correct.

**Cancel** ends work you no longer need. Use **Kill** when an agent goes off track and you do not trust its unfinished output. Choose **Kill task** in the task details or the **Running** list, or **Kill worker** on one worker, and confirm once. Open requests close without approval, a running merge check stops and the combined branch returns to its last good revision. Work that was already combined stays.

**Killed** means Mandoor confirmed that everything stopped. **Kill not confirmed** names what is in the way, keeps the slot and offers **Try the kill again**. Files of a killed worker stay in its worktree for you to inspect. Kill cannot undo actions that already ran. Before you confirm, and afterwards under **Killed work**, Mandoor lists the actions you approved in that task.

Once the stop is confirmed you can save a reason, then write what the next attempt should do differently and choose **Review restart**. **Restart with corrections** starts a fresh session from the last combined revision with the original brief and your correction. It leaves out everything the killed attempt said and was allowed to do.

**View changes** lists the commits and files that the killed work left in its own worktree. **Discard changes** deletes them for good after one more confirmation. If a file changed after you looked, Mandoor keeps everything and asks you to look again.

If Mandoor itself stopped in the meantime, it ends the leftover process the next time it runs, but only after checking that it is the same process. This check has passed on macOS and Linux ARM64 with simulated agents and CLI fixtures. Hermes Agent always shows **Kill not confirmed**, because its gateway can go on after Mandoor stops the client.

### Tell running workers something new

Not sure which action you need? Choose **Which action fits?** in the task details. It groups what you can do now into **Add information**, **Change direction**, **Stop** and **Fix a problem**. Each action names its effect, the workers it reaches and the work that waits for them. For a problem, it also shows the recorded cause. The guide runs nothing itself.

On a running task, choose **Add Context** to share more information or **Steer** to replace an earlier instruction. The task controls select all eligible workers by default. The controls on a worker’s card select just that worker.

Check the recipients and write your message. Type `@` to choose a project text file with the arrow keys and Enter. Escape closes suggestions. You can also list paths in the files field. If a path appears in both places, its contents are included once.

On a simulated worker, **Attach file** or paste an image or copied files into the message. You can add up to ten files, each up to 10 MiB. Check the thumbnails and file names before sending. Removing an item or changing a project file after review requires another review. Mandoor keeps private copies while the task is open. If one goes missing or changes before a queued worker can receive it, the receipt shows **Attachment unavailable**. Attach it again and review a new update.

If you name a worker or a file someone is changing, Mandoor suggests recipients and explains why. Choose **Select the suggested workers** to apply the suggestion.

For example, to remind only the Developer and Tester to exclude archived orders, deselect the Reviewer. Sending context leaves the Developer’s pending approval open.

![Add Context with the Developer and Tester selected, the Reviewer unselected and the Review update button below the message](docs/screenshots/add-context.png)

Choose **Review update** to check the exact message, then **Send update** to deliver it before each recipient’s next step. The task lists who received it. If another update goes out first, review yours again. If a restart interrupts confirmation, Mandoor marks the receipt **Unconfirmed** and does not send the update twice.

**Pause** stops a worker or the whole task after the step that is running. **Resume** continues from there, unless somebody changed the worker's worktree in the meantime. Both work with the simulated agent only. Codex cannot receive updates during a run. For a completed answer, use [Follow up](#follow-up-on-a-completed-answer).

Choose **Replan** to change work that has not started. Edit its instructions, its write scope or whom it waits for, remove it, or use **Add work for** to add a worker. You can also add, change or remove results. Then choose **Review changes**. **Apply these changes** updates only the work listed there. Running and finished work stays as it is.

While a mock task is waiting for a release decision, open **Replan** to change an independently checked result. Enter the replacement and choose **Review replacement**. Check the direct and downstream workers, results and candidate that will expire. **Replace and repeat checks** starts a new owner attempt and repeats the affected work. Unrelated findings remain valid. Earlier replies cannot satisfy the new checks, even if the commit is unchanged. This works for finished simulations that can repeat without file edits. The mock treats every dependency as a handoff.

### Hear when a task needs you

Open **Settings → Sounds** to preview the cues, change volume, turn individual events on or off and enable a reminder every five minutes while a request waits. **Need Input** and **Account out of credit** share one cue. The start and cancellation tick is off by default. Use **Mute sounds** in the status icon menu to silence this flavor. Closing the window leaves sounds active while the status icon is running. **Quit UI** stops notifications.

The macOS player uses NSSound. Windows uses WinMM. Linux looks for `/usr/bin/paplay` first, then `/usr/bin/aplay`. If neither is installed, or the device fails, visible notifications still work. Windows checks the user's [notification mode](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotificationmanagerforuser.notificationmode) and [Shell notification state](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shqueryusernotificationstate). Linux checks the [GNOME banner setting](https://discourse.gnome.org/t/how-do-detect-do-not-disturb-via-dbus/17783) with gsettings or the Plasma notification service's Inhibited property with busctl. A suppressed cue is skipped. Detection depends on the desktop, available tools and OS version. Windows and Linux still need native playback tests. Use **Mute sounds** for guaranteed silence, including during macOS Focus.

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

The Claude test fixture uses separate working, home, configuration and temporary folders. It checks sign-in inside the same private profile before sending any fixture data. It rejects project markers in ancestor folders, unexpected workspace or permission reports, hooks, skills and files left behind. Run `MANDOOR_CLAUDE_CLI=/absolute/path/to/claude cargo test --locked --offline --lib claude_installed_help -- --ignored` with a trusted CLI to check help and version only. A signed-out Claude profile may return exit code 1. Mandoor reports **Signed out** only when that command also returns an explicit negative sign-in result. A positive result with a failed exit is rejected.

On macOS, `MANDOOR_CLAUDE_CLI=/absolute/path/to/claude cargo test --locked --offline --lib claude_installed_offline -- --ignored` checks an empty profile under a test-only sandbox. It first checks that an outside file read, a write and launching a helper are denied. It checks the version, plugin and MCP listings, and account status without access to a personal profile. The empty Claude Code 2.1.358 profile reported six enabled built-ins, including the AGENTS.md reader, and no configured MCP servers. Trial launches reject enabled plugins, incomplete plugin reports and ancestor AGENTS.md files. MCP discovery can start health checks, so this diagnostic runs only in the sandbox. The test also sends three control requests without a user message. Both an empty profile and a profile with a synthetic hook reported four agents and no MCP servers. The fixture rejects missing or duplicate replies, settings, hooks, agents, commands, servers and changes to the model or permission mode. A synthetic plugin supplied by flag did not appear in the control report. The trial rejects automatic remote control, existing work and unfamiliar policy states. Managed hooks and authenticated turns remain unverified.

Hermes chat can keep running on its gateway after the client exits. The optional tests below import a trusted local Hermes installation with its gateway dependencies. One checks schemas and the frozen session policy. The other opens a private WebSocket over a connected socket pair inside a disposable profile. No listening port is opened. It uses Uvicorn's SansIO WebSocket implementation, Starlette and websockets. A Python audit hook blocks external connections and subprocesses. Blank sessions with an unloaded agent are rejected. The installed turn runner must reuse the reviewed agent after reconnect, match its inventory at the stubbed conversation and stop on cache eviction.

The recovery check uses empty ledger entries. The owner looks up the original input for the same client and session without resubmitting it. A queued cancellation and a simulated interruption both need a matching terminal receipt. A separate probe sends an empty entry through the installed scheduler. Its safe mode needs a separate worker, so the test stops at the launch boundary. The agent inspected in the owner process cannot vouch for that worker. Replacing the owner over the same temporary store leaves a claimed turn unknown. Its slot stays reserved. The tests use a synthetic identity and a fixed route. A separate interpreter exercises the installed managed worker constructor with a synthetic reservation and stops just before the conversation. Owner RPC and credentials are simulated. A separate crash test exits after a claim and verifies that a fresh owner keeps the following entry queued. Live worker identity, authentication and cancellation remain unverified.

```sh
MANDOOR_HERMES_PYTHON=/absolute/path/to/venv/bin/python \
MANDOOR_HERMES_SOURCE=/absolute/path/to/hermes-agent \
cargo test --locked --offline --lib hermes_installed -- --ignored --nocapture --test-threads=1
```

## Codex CLI preview

The built-in agent ID `codex` is available when the coordinator has no profile with that ID. You can also supply a uniquely named profile with `adapter: codex` and an optional model. Executable paths stay in each flavor's local `settings.yaml`. The starter coordinator can remain unchanged.

1. Install a compatible native [Codex CLI](https://developers.openai.com/codex/cli/reference/) and sign in with `codex login`. Use the same user account as the desktop. The adapter does not forward shell API key variables.
2. Select your coordinator, then open **Settings → Codex CLI**. Check the absolute path to a trusted `codex` or `codex.exe` executable before choosing **Check & enable**. This runs a CLI version check and a local login check. The optional command `mandoor --check-codex /absolute/path/to/codex` performs those checks without enabling the adapter.
3. In **New Task**, select **Ask** or **Plan**, choose a project and role, open **Edit assignments**, and enter agent ID `codex`. Leave Model blank for inherited defaults. You can instead save a project or worker default. **Task** requires the mock adapter in this build.
4. Review the prompt and every worker's resolved context. **Send to Codex** authorizes sending the project name, role, instructions, references and prompt to the provider for each Codex worker. This consumes model quota. Exclude sensitive files and credentials. Login is checked again before disclosure. Model entitlement can still fail at execution.

The runtime launches [non-interactive Codex](https://developers.openai.com/codex/noninteractive/) with a temporary working directory, read-only sandbox, user configuration disabled, ephemeral sessions, and search, shell, hooks, plugins, apps and subagents disabled. The prompt travels through stdin. It cannot browse the project to fill gaps in the supplied context. Completed message events update the session. Raw stderr and reasoning are discarded. Interactive input, approvals, writes and automatic retries are unavailable in this adapter.

**Sessions** and the task details show process status and elapsed time since the last CLI event. A quiet worker stays active. Silence never triggers cancellation or retry. When the CLI reports token counts, Mandoor saves input, cached input and output counts per worker in the local journal. These counts measure usage for the turn. Mandoor does not estimate remaining quota from token counts.

A UI restart reconnects to the runtime. An abrupt runtime restart leaves dispatched Codex work **Interrupted**. **Verify stop & mark failed** checks for the previous process group on Unix or the previous PID on Windows before releasing the slot. This cannot recover the original answer. Windows uses [job objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) configured to stop their processes when the runtime closes. A queued worker can still start after restart if the reviewed executable matches. A changed or disabled executable blocks it. Native Windows and Linux testing is pending.

### Follow up on a completed answer

Open a completed Codex **Ask** or **Plan** in task details and choose **Follow up** on the worker you want. Write the next question or correction. You can name the instruction it replaces. Type `@` to select project text files or enter their paths separated by commas. File and image uploads are unavailable for Codex follow-ups. Choose **Review follow-up** to see the original brief, the earlier answer, the update, references, account and model. **Back to edit** leaves the prompt unsent. **Send follow-up to Codex** starts a separate read-only session and consumes model quota. The runtime keeps the original prompt and the new answer linked in the same task. It sends no automatic follow-up.

Only the latest completed attempt for that worker is eligible. A changed role, account, model, original reference or executable requires a new task. A change to a newly added file after review requires another review. New sessions receive the previous final answer as quoted evidence. Tool calls, prior approvals and internal reasoning are excluded. This flow has been tested with a local CLI fixture.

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

The local starter checkout has 36 editable roles. The 12 original roles still work on their own. Run `mandoor --check-coordinator /path/to/checkout` to validate a folder without selecting it. Here is a minimal `coordinator.yaml` for a custom checkout.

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

In the starter manifest, `specializations` can verify a module before suggesting a role. The Flutter check requires `dependencies.flutter.sdk: flutter` in the module's pubspec. Go requires a module declaration in go.mod. Use `requires: rust` or `requires: node` for a named Cargo or Node.js package. To use the same checks, add the corresponding Markdown files to `worker/` and append these entries.

```yaml
specializations:
  mobile-developer: {parent: developer}
  flutter-developer: {parent: mobile-developer, requires: flutter}
  backend-developer: {parent: developer}
  go-developer: {parent: backend-developer, requires: go}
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

At startup, Mandoor checks the journal version, checksum, event sequence and worker assignments before scheduling work. Journals of versions 1 through 8 upgrade to version 9 on the next write. After that, use a build that understands version 9. The desktop and runtime use protocol 8 for shared outputs, attempt approvals, exclusive resources and private draft versions. A journal from a newer Mandoor is left alone, and the message names the version that wrote it. If recovery stops, preserve the entire runtime directory, including hidden files, before restoring a known good backup. A staged file is never promoted automatically.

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

### Run the core tests on Linux without a toolchain

With Python 3, the Rust musl target and Cargo dependencies cached on the build machine, run `python3 scripts/build-linux-checks.py aarch64 /tmp/md-final`. The script builds both flavors and the three synthetic CLI helpers into `target/linux-checks/aarch64-unknown-linux-musl.tar.gz`. Use `x86_64` instead for an Intel or AMD guest. The second argument is the absolute destination directory on the guest. The tests use it to locate their own binaries.

Copy the archive to a disposable Linux guest with Git and run the following there. Use a new private directory matching the build argument. These checks run no graphical interface or live prompts.

```sh
set -e
mkdir -m 700 /tmp/md-final
tar -xzf aarch64-unknown-linux-musl.tar.gz -C /tmp/md-final
cd /tmp/md-final
for flavor in dev prod; do
  for suite in lib foundation specializations workflows ipc worktrees; do
    "./$flavor/$suite" --test-threads=4
  done
done
```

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
