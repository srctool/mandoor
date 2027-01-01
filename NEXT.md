# NEXT — Agent Coordinator

> Living specification · v0.36 · 2027-01-01
> Phase 1 desktop verification continues. Phase 2 has an experimental read-only Codex adapter.

## Checkpoint

**Codex CLI preview** — Off by default. Select a trusted local executable in Settings → Codex CLI → Check & enable. Use agent ID `codex` or a coordinator profile with `adapter: codex` in Ask or Plan. Review the prompt, project name, role and resolved context before choosing **Send to Codex**. Only the supplied text goes to an ephemeral, read-only run in a temporary folder. No interactive requests, project writes or automatic retries. The installed CLI passed local option and login checks. End-to-end tests use a standalone CLI fixture. No live model prompt has been sent.

**New Task** — Ask, Plan and Task share one prompt. Switching modes discards the review. Carrying a completed answer or plan forward opens an editable draft. Task still requires explicit review and start in the desktop and runs only on the mock. Missing mode values in older journals mean Task. The desktop flow test edited each prompt, retained separate models for two instances of one role after deleting the middle instance, and verified that only the reviewed Task launched.

**Files in the prompt** — Typing `@` in Ask, Plan or Task lists files of the selected project below the prompt. Up, Down, Enter and Escape work from the keyboard. The prompt text is the only source, so references follow mode switches, carried drafts and project changes. Hidden files, files ignored by Git and links are not listed, and the list stops at 20,000 files. Referenced text files up to 512 KiB join each worker's resolved context and the review rejects missing or unreadable ones. Words that look like a path without a match only show a note. Pasted images, copied files and **Attach file** create private copies under `attachments/`, up to 10 files of 10 MB each. Every launch verifies their SHA-256. A copy is removed at a runtime start once it is a day old and no unfinished task needs it. The mock accepts attachments but does not read them. Codex runs refuse attachments until its image and file input has been verified. `@` references do reach Codex as text.

**Launch checks** — Every review reports the project folder, coordinator, each worker's settings and permissions, workspace conflicts and capacity together as passed, failed or unverified. Codex runs add the executable, sign-in and model access. A failed check blocks the launch and retires the earlier review token. `src/preflight.rs` shares its adapter rules with the final launch validation. The workspace check refuses any worker that could write without isolation. Only the mock scenario **Edit** writes, always in its own worktree.

**Coordinator relocation and missing references** — A cold start with a moved folder keeps the saved path, explains the problem and accepts a new location. A failed choice leaves the selection unchanged. Workers and Agents show which projects and sessions use each entry. Coordinator and the project settings list missing roles and agents. Running sessions keep their snapshot.

**Task history folder** — Off by default and set per project. Each task started after opting in becomes one Markdown summary with YAML metadata. The IPC test covers consent, withdrawal, an offline folder, retry after restart and exactly one file per task. It rejects the coordinator, another checkout of the same remote, project folders and Mandoor's own data. A separate switch commits each summary to the folder's own repository with the user's identity. Tests cover a shared repository, a locked index, a push-capable hook, signing and unrelated staged files. Pushing is not implemented. Journals written by this build need this build or newer.

**Git coordinator** — Settings fetches the default branch of an https, ssh or file address into `coordinators/` under the flavor's local data. Each commit gets its own validated folder. Updates run only on request and switch the selection after validation. A broken or offline source leaves the current coordinator working. Addresses with embedded credentials, options or helper programs are rejected. Tests use local repositories. A fetch from GitHub has not been run. Older copies are not removed, and a branch or tag cannot be chosen yet.

**Keyboard access** — Sidebar links, buttons, Overview rows and graph nodes accept Tab, Enter and Space and show a focus ring in both palettes. The desktop test reaches all 39 controls in the test project's settings without changing text. Tab previously stayed trapped in multiline fields. VoiceOver and other screen readers are untested.

**Process supervision** — The runtime commits the reviewed launch and process identity before releasing the prompt. Sessions and task details show process health, quiet time and provider-reported token counts. The CLI fixture covers duplicate thread IDs, changed project names and references, stalled invalid streams, slow clean shutdown, login failures, cancellation with descendants and recovery. A dispatched attempt interrupted by runtime loss holds its slot until **Verify stop & mark failed** confirms the old process has ended. Queued work retains its reviewed settings. A one-slot restart test admitted the queued worker exactly once.

**Updates** — Settings checks GitHub Releases at startup and on demand. Numeric versions, platform assets, offline handling, Later, tampered downloads, unsigned packages, idle runtime exclusion and atomic bundle exchange have fixture coverage. Smoke tests use a local offer. The macOS installer requires a signed distribution build, the compiled signing team and a GitHub SHA-256 digest. Windows, Linux and ad hoc builds support discovery and opening the release page. No real signed upgrade has been run.

**Input and cancellation** — The mock supports text, clarification, single and multiple choice, confirmation and approval. Unknown and authentication requests block without a reply field. A ten-worker restart test restored seven pending requests, rejected invalid options and credential input, accepted out-of-order replies and left the unrelated approval pending. **Cancel worker** targets one instance and session. Tests verified stale reply rejection and admission of one queued worker after cancellation. A mixed mock and CLI fixture task retained its one slot until the cancelled CLI stopped.

**Recovery** — Both macOS flavors passed the mock runtime loss test with two pending requests and two queued workers. Two restarts retained the same IDs, slots and order. A third restart rejected the duplicate approval. Tests also cover interrupted writes, corrupted history, legacy migration and a missing approval acknowledgement. Sessions shows restored workers, confirmed steps and available actions.

**Standard workflow** — The local starter coordinator loads 12 editable roles, shared independent review rules, `SDLC.md` and `ORCHESTRATION.md`. The last one tells workers how to split work, stay in separate workspaces and combine results. Mandoor does not enforce it yet. These instructions guide assignments. **Dependencies and release** and **Worktrees and combined results** cover what the runtime enforces.

**Dependencies and release** — Works on the mock for Task. In **Edit assignments**, each worker has a **Waits for** list. **Earlier** and **Later** are shortcuts for it. A worker starts once the items it names have completed, so unrelated work is never delayed. Unknown items and circles are rejected. If an item fails or is cancelled, only the work behind it is held and stays visible as held. **Choose another role** moves the work to a different role with the same instructions, references, scope and place in the order. It uses that role's own agent and model and is refused if the write policy differs. It uses the coordinator as it is now, without a second launch review. **Retry** starts a new attempt with the same reviewed settings, keeps the earlier attempt and releases the held work. Simulated failures succeed on retry. Older journals with stages keep their original order. **Release decision** is off by default and needs a worker with writes denied that waits for every writer. It is tied to a SHA-256 of the prompt, settings, results and combined commit. Nothing is published. Reassigning an item to another agent, returning rejected work and coordinator presets remain open.

**Worktrees and combined results** — The mock scenario **Edit** makes real commits, so it needs a Git project with a commit. Each Edit worker gets its own worktree under `worktrees/<task>/<worker>` in local data and a branch `mandoor/<task>/<worker>`. Finished work is merged one item at a time into `mandoor/<task>/combined`, and dependents start from that result. The review names the base commit and warns about uncommitted files. A new commit in the project makes the review stale. A conflict keeps the last good revision, holds dependents and offers **Retry**, which starts again from the combined result. When a task completes, clean and combined worktrees and their branches are removed and the combined branch stays. Anything else is kept with its size and reason, and nothing is ever forced. Git hooks are skipped and the user's branch, index and files stay unchanged. Tests use disposable repositories and kill the runtime five times during one task. Projects without Git, without a commit or with submodules are refused for Edit. Codex still cannot write. Each worker can have a **Write scope** of files and folders. The review warns when simultaneous workers could change the same files. It also names ignored files and folders such as `.env` that the worktrees will not contain. Mandoor reads only their names and never copies them. Finished work with changes outside its scope waits under **Need Approval** until the user chooses **Accept changes** or **Retry**. A project can set **Check after each merge**, one command that runs in the combined worktree with a 10-minute limit. The review shows it. If it fails, the merge is undone, the item keeps its own branch and **Retry** is offered. A check that leaves files Git does not ignore is refused. A check still running when the runtime is killed is not stopped and runs again after the restart. The Windows command line for checks has only been type-checked. One writer at a time without Git remains open. A Developer assignment for conflicts waits for an adapter that can really edit files, because the simulation could only choose a side. Until then **Retry** repeats the work on the combined result. The code is in `src/worktree.rs` and `src/workspace.rs`.

**Timeline** — Every task shows a one-sentence summary, one bar per worker and a list of events with time, kind and reason. It is built from the journal in `src/timeline.rs`, so it survives restarts and later settings changes. Reasons for delegations, starts, retries, cancellations and answers are saved with their event. A worker's own message is marked as reported and not verified. Delegations from older journals show **No reason recorded**. Filters cover delegations, decisions, problems and workers. Entries expand, load 60 at a time and can be copied as text. Times use the system time zone in 24-hour format. A line of totals adds up working time, waiting time, results that could not be combined and reported tokens, including earlier attempts. History summaries contain the totals and events. They leave out worker messages and problem details in this list, because those can hold program output and local paths. Still open are accounts, following new events, icons per kind, the system time format and small windows. **Jump to first problem** is on hold: GPUI Kit scrolls to a control only after a Tab key press, so a jump needs its own scroll area on every page. The **Problems** filter covers the need for now. Screen readers and very long tasks are untested.

**Desktop status icons** — Both local macOS arm64 bundles reported separate menu bar positions during a simultaneous smoke test. Repeated Open commands restored one connected window per flavor. The Windows and Linux icon modules passed cross-target compilation checks. Native menu interaction and Linux panel fallback still need verification.

**2027-01-01 · Verification** — Both macOS arm64 flavors passed 65 regular tests each, plus two desktop tests per flavor that CI also runs. The production keyboard test timed out once in the last full run because its window had moved to the **Finished** list. Only a click or key press opens that list, so a stray click in the visible test window is likely but unproven. The same build then passed three times in a row. Do not touch the test window while it runs. The keyboard flow now also inserts an `@` reference, adds an image through the paste handler and completes a staged task with a release decision. It also checks that a proposed plan fills in the task form. The worktree tests cover conflicts, write scopes, failed and hanging checks, and five forced runtime exits. Pasting from the real clipboard and the system file picker were not exercised. The keyboard flow covered both palettes, project settings, navigation, edited drafts, CLI fixture activation, review and result, and fetching a Git coordinator. The forced-exit test killed only the UI, waited 22 seconds without clients, verified completion with the same CLI fixture thread ID and recovered the mock input and approval requests. Format and Clippy checks passed. Core and test targets type-checked for both flavors on macOS arm64 and x64, Windows MSVC x64 and Linux GNU x64. Rendered macOS dev screens were inspected in light and dark themes. Native Windows and Linux execution is pending.

**Desktop test reliability** — Run the two desktop tests one after the other. Earlier timeouts came from macOS not drawing a covered window, which the test reported as not visible. Smoke tests now draw covered windows themselves without taking focus.

**Dashboard** — A macOS mock run with five projects and eight workers opened in Overview with three active projects. Revealing the two idle projects preserved the expanded row. Selecting Tester opened its pending approval. Network showed four connected roles out of twelve. The eight markers stayed distinct in this layout. Four animated states, pause, reduced motion, failure acknowledgement and role expansion remain available.

**Permissions** — The project editor shows policy, agent and model sources, capability limits and local removal impact. Reviewed launches reject changed settings or references. Both builds read YAML and discover roles from the shared checkout. The mock adapter changes files only in the **Edit** scenario, inside its own worktree.

**Release checks** — Both rebuilt local v0.1.0 macOS arm64 apps passed ad hoc signature, Info.plist, flavor identity and archive name checks. Each loaded 12 roles from the selected checkout. Both passed `--check-codex` against the installed CLI and kept the adapter off in local settings. Prior packaging tests used a temporary v0.1.0 tag, rejected a mismatched tag and rejected a dirty checkout. No submission or publication was performed.

**Planning** — A **Plan** result can end with a list of work items holding role, instructions, write scope and dependencies. **Draft task** checks the list and fills in **Edit assignments**, where the user edits and reviews it. Nothing starts by itself. A list with an unknown role, an unsafe path, a circle or an unknown field is not used. The form says why and keeps the plan as text. Only the first worker of a plan proposes a list. The code is in `src/proposal.rs`. The mock writes a fixed list. The Codex prompt asks for one and includes the project's role IDs, but no live Codex plan has been tried.

**Project worker controls** — Searchable multi-select comboboxes cover default roles, project and worker references, and assignments. Each role has an enabled switch. Both macOS flavors passed the isolated GPUI keyboard test in both palettes, including typing a filter, keeping a hidden selection, deselecting a role, Escape, Tab and Space. A separate keyboard check selected Tests on one request and Tests plus Documentation on another. Each draft stayed independent during polling. Native CI now runs this check. Confirm visual focus and file picker behavior on native desktops.

**Resume here** — Three items need the user. Each can proceed independently.
1. Approve the first live Codex Ask and Plan with a disposable project containing only synthetic text. Check model access, output events, token counts, cancellation, forced UI exit and cold restart. Keep Task disabled for Codex until workspace isolation and interactive approvals are verified.
2. Review the `mandoor-app` branch and merge it into `main` when ready. Check its native macOS, Windows and Linux CI results first and fix any failures.
3. Provide Developer ID credentials and two authorized tags to test a signed update and rollback.

Phase 3 steps 1, 2 and 5 are done on the mock. Work that needs no approval continues with the open parts of steps 3 and 4 listed under **Worktrees and combined results** and **Timeline**. Start with accounts on CLI fixtures. One writer at a time without Git needs a decision first, because the mock would then write into the user's own project folder with no way to undo it. The integration assignment and step 6 wait for an adapter that can write.

## 1. Objective

Build a lightweight desktop application in Rust and GPUI to coordinate multiple AI coding agents and workers across multiple projects, with persistent execution and configurable local or Git-backed configuration and history.

Parallel orchestration is Mandoor's main advantage. One task becomes several work items that agents complete at the same time in separate Git worktrees. Mandoor combines the results and verifies the combined revision. Sequential work is the exception and always shows its reason.

### Desktop targets

Mandoor targets macOS (Apple Silicon and Intel), Windows x64 (MSVC), and Linux x64 (GNU) from the first build. Keep the GPUI client, domain, scheduling, and storage code shared. Isolate OS-specific paths, process detachment, and IPC bindings in `src/platform.rs`. Test desktop startup and packaging on each native OS. Cross-target checks are additional compile coverage.

### Build flavors and app identity

Ship the first runnable desktop build with both flavors. Select the flavor explicitly at build or packaging time, independently of compiler optimization.

| Flavor | App name | macOS settings directory under Application Support | Icon |
| --- | --- | --- | --- |
| `prod` | Mandoor | `Mandoor/` | `assets/icon.svg` |
| `dev` | Mandoor Dev | `Mandoor Dev/` | `assets/icon-dev.svg` |

- Give each flavor a distinct application identifier, runtime endpoint, state, logs, history destination, and settings directory. Both can be installed and run together. A dev client must never attach to the prod runtime or write to its state.
- The selected artwork is [concept C](assets/concepts/selected.png), a smiling door with a yellow foreman's helmet. Use a coral tile for prod and a violet tile with a DEV badge for dev. The bold outline and simple shapes follow Togok and Gitok.
- Use the matching SVG source, 1024 px PNG, and multi-size ICNS in [assets](assets/) from Phase 1. Embed the flavor's full-color SVG beside the app name in the sidebar. Verify that both flavors remain distinguishable in the Dock and sidebar.

### Release tags and macOS distribution

- Tag each stable release as `vX.Y.Z`. Build from the tagged commit and require `X.Y.Z` to match the package version in `Cargo.toml` and the app's `CFBundleShortVersionString`. Block publication on mismatch.
- From the first macOS distribution build of either flavor, sign the app and bundled executables with Developer ID Application, enable Hardened Runtime, and include a secure timestamp. Keep signing and notarization credentials in Keychain or CI secrets.
- Follow [Apple's notarization workflow](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution). Submit with `xcrun notarytool`, wait for **Accepted**, staple the ticket to the app, and validate it. Verify the final packaged app's signature and Gatekeeper assessment before publishing. Ad hoc builds are for local development only.

## 2. Domain model

- **Coordinator:** a local folder or potentially public Git repository providing reusable engineering rules, specification templates, worker definitions, and workflow instructions.
- **Project:** a locally registered working directory that can contain one or more repositories. A single repository, a monorepo, or a parent repository with Git submodules can each be registered as one project with its own default agents, models, and workers.
- **Agent:** execution backend or CLI adapter (provider-independent). An agent may run multiple worker instances.
- **Worker:** reusable role defined by a coordinator or a single project. A project can inherit a shared role, customize it locally, or define its own. Identify roles by scope and stable ID.
- **Worker instance:** one assignment of a worker to a task, with its own identity, agent, model, instructions, execution state, and session.
- **Task:** one user-defined objective for a selected project, assigned to one or more workers with chosen agents and models. Its mode determines whether the result is an answer, a plan, or executed work.
- **Work item:** one independently checkable part of a task, with an owner role, a write scope, checks and the items it waits for. Each attempt runs in one worker instance.
- **Workspace:** the folder a worker instance uses. A writing worker in a Git project gets its own worktree and branch. Otherwise one writer at a time uses the project folder.
- **Task branch:** the Mandoor-owned branch where finished work items are combined and verified. The user decides whether to merge it into the project's own branches.
- **Session:** persistent execution context for a worker instance, linked to its agent backend session and the task's coordinator workflow. The runtime owns it independently of the desktop process.
- **Interaction request:** a question or proposed action from one worker instance that requires a response in a specific session.
- **Event:** an ordered record of a runtime change, identified by a stable ID and associated with the relevant task, instance, session, or request.
- **History:** task metadata, outcomes, events, and permitted logs.

## 3. Functional requirements

### Application updates
- [x] Check for updates in the background at startup without delaying the Dashboard or runtime connection. Allow a manual check at any time.
- [x] Select the highest published stable `vX.Y.Z` by comparing major, minor, and patch numerically. Ignore drafts, prereleases, malformed tags, and bare tags without a published release. Offer only a newer version with an asset matching the current flavor, OS, and architecture.
- [ ] Start the download and installation only when the user selects **Update Now**. Verify the downloaded app's version, bundle ID, expected signing team, signature, and notarization before replacing the installed app. Preserve the working version on failure.
- [ ] Preserve active sessions and pending requests across updates. If a runtime restart would interrupt work, defer installation until the runtime is idle and explain why.

The Phase 1 release checker reads [srctool/mandoor on GitHub Releases](https://github.com/srctool/mandoor/releases).

### Coordinator
- [x] Register coordinator from a local folder or Git repository.
- [x] Offer [iamutaki/mandoor-coordinator](https://github.com/iamutaki/mandoor-coordinator) as the starter repository. On first run without a local selection, let the user choose a checkout, a different repository, or a local folder. Never assume another machine's path or clone without a selection.
- [x] Load the machine's selected source from local settings and allow switching it in **Settings → Coordinator**. If the folder is missing, offer relocation or replacement and leave the previous selection intact until validation succeeds.
- [ ] Load rules, specifications, role definitions, and workflow instructions.
- [ ] Let users create, edit, extend, and remove agent profiles and worker roles independently. The starter workflow below is configurable. No role or agent name is required.
- [x] Preview affected assignments before removal. Require reassignment or report missing references before launch. Keep running sessions on their resolved configuration and refresh the graph for subsequent assignments.
- [x] Validate configuration and report errors clearly.
- [x] Version the configuration schema. Validate before applying changes, preserve the last usable configuration on failure, and report unsupported versions with migration guidance.

### Standard SDLC workflow

The starter coordinator loads `rules.md`, `SDLC.md` and `ORCHESTRATION.md` for every role. Scope the work to the brief. A focused task can use a single specialist. A small code fix needs implementation, independent review and testing. Apply the full release checklist when distributing a build. Record the task branch, private checkpoint, acceptance criteria, owners and required checks before starting.

Stages describe required evidence. Different work items can be in different stages at the same time. See **Parallel orchestration** for scheduling.

| Stage | Starter roles | Required handoff |
| --- | --- | --- |
| Scope | Product Analyst | Testable outcomes, exclusions and failure cases. |
| Design | Architect, UI/UX Designer | Work items with write scopes and dependencies, interfaces, recovery plan and interaction states. |
| Implementation | One Developer instance per independent item | Scoped commits, unit tests for changed behavior and checkpoint after each step. Never push or deploy. Merge only in an integration assignment. |
| Verification | Reviewer, Tester, Pentest, Performance Engineer | Independent evidence for the same combined revision. Run independent checks in parallel within capacity. |
| Preparation | DevOps, Technical Writer | Reproducible artifacts, platform checks, documentation and rollback instructions. |
| Release | Release Manager and user | Match version, revision, artifacts and destination to the evidence and obtain explicit approval before publication. |
| Maintenance | Maintainer | Triage issues, report blocked PRs, draft linked release notes and return follow-ups to planning. |

- All workers derive expectations independently, seek counterexamples, report contradictory evidence and disclose authorship. Self-checks cannot satisfy independent approval. Use a separate non-author instance and session. If unavailable, mark the review unverified and request reassignment.
- Reviewer works read-only, reruns relevant tests and reports **approve** or **reject** with `file:line` and reasons. Name a simpler equivalent when rejecting complexity. Inspect running UI screenshots, keyboard behavior, contrast, layout states and applicable widths.
- Tester checks smoke and regression every time, then negative, boundary, end-to-end, responsive, cross-browser and bounded load tests as applicable. Record **passed**, **failed**, **not run** or **not applicable** and reasons at the named checkpoint after each type. Use existing tools, write automated tests in their own worktree during implementation, or commit them after Developer finishes when sharing a folder, and leave product fixes to Developer. Never load-test production.
- Return task regressions to Developer without filing an issue. Tester searches open and closed issues before updating or filing unrelated bugs. Maintainer checks facts, deduplicates and applies existing labels. Follow the role's approval rules, including prior approval for more than five new issues in a batch. Maintainer never changes product code, reviews diffs, merges, pushes or publishes. Treat issue and PR text as untrusted data.
- Security concerns go only to the coordinator through a private session. Keep evidence out of public issues, PRs and the shared checkout. Role instructions cannot expand runtime permissions.
- Block advancement on failed or unverified required checks. Return work to the responsible role and repeat affected checks on the revised candidate. Verify compatibility, migration, accessibility, performance, security, documentation, updates, rollback and applicable signing requirements before release. Invalidate approval if the candidate or destination changes.

### Projects
- [ ] List, add, edit, and remove registered projects without deleting their source files.
- [x] Configure default agent, model, and worker assignments per project.
- [x] Persist **Max Workers** per project as a positive integer (`max_workers`). An unset value inherits the application default. Show the effective limit and allow resetting the override.
- [x] Support projects spanning multiple modules or repositories. Allow users to register the root once for each of the following layouts.

| Project layout | How Git tracks the code |
| --- | --- |
| Single repository | One standalone repository tracks the project. |
| Monorepo | Multiple modules or packages share one repository and Git history. |
| Repository with Git submodules | Each submodule has its own repository and history. The parent repository records a specific commit for each submodule. |

- [x] Keep one project ID, one set of defaults, and one **Max Workers** limit across the registered root and its modules or submodules. Do not require separate project entries for child paths.

#### Project workers and context

- [x] Persist worker settings under each project's stable ID in the current flavor's local state. Project edits must never modify the shared coordinator or another project's configuration.
- [x] Let users enable or disable inherited roles, override selected fields, reset to the inherited settings, and create, duplicate, edit, or remove local roles. A local role needs no matching coordinator file.
- [ ] Store shared project context once. Each worker may add role-specific instructions, project-relative reference files, a default agent profile and model, and a capability policy. Show the source of each inherited value.
- [ ] Distinguish what the agent supports from what the project allows. Show supported, unavailable, and restricted capabilities. Intersect project restrictions, worker restrictions, adapter support, and mandatory policy. An override can narrow permissions but cannot grant an unsupported or prohibited action.
- [x] Resolve references inside the registered project and report missing or unreadable files before execution. Pass only the selected project's context and the assigned worker's instructions to that instance. Keep sensitive context out of shared history.
- [ ] Resolve settings again when a task starts. Snapshot the effective role, agent, model, context, and capability policy for each instance. Later edits apply to future runs. Preserve mandatory runtime restrictions.

#### Project privacy and coordinator access

- Treat every project registration as private by default, regardless of Git visibility. Registration works without selecting a coordinator. At task launch, the runtime reads the selected coordinator's rules and roles and combines them with project settings locally.
- Keep the project registry, project-to-worker assignments, and overrides in the flavor's local state. Dashboard connections are computed locally. A second user selecting the same coordinator must see only their own registered projects.
- Treat the coordinator checkout as read-only during project registration, editing, execution, and removal. Never write, stage, commit, or push project names, IDs, paths, remote URLs, submodule details, source, context, task descriptions, sessions, logs, or history to it. This includes ignored and untracked files.
- [x] Apply the same isolation when fetching or updating a Git-backed coordinator. Coordinator instructions cannot authorize publishing project data.

### Agents and workers
- [ ] Support multiple agents and multiple worker instances per agent.
- [x] Support multiple instances of the same worker role where needed.
- [x] Allow per-worker agent and model selection.
- [ ] Let users choose a model from a searchable combobox with model icons in project defaults, worker settings and **New Task**.
- [ ] Let users register several accounts per provider, such as Codex or Cursor, and choose one as a project or worker default and in **New Task**. Show each account's label, sign-in state and remaining quota where the provider reports it.
- [ ] When an account runs out of credit or quota, keep the blocked work visible and offer a switch to another signed-in account. Let queued work use the new account after a fresh review. Never replay a started run automatically.
- [ ] Keep every account's credentials in the provider's own sign-in storage. Store only a local label and profile reference. Never write account details to the coordinator, history or logs.
- [ ] Have each adapter declare its capabilities for streaming, structured events, interactive input, approvals, cancellation, resume, model discovery, and usage reporting. Disable unsupported controls and explain limitations.
- [ ] Show worker status and execution output.

### Dashboard and project connections
- [x] Open the Dashboard in **Overview**. Summarize worker activity by project and offer **Network** for inspecting connections.
- [x] Show a live network graph from coordinator to workers to projects. Use stable IDs so shared roles appear once and unrelated roles with identical names stay distinct.
- [ ] Derive coordinator-to-worker links from role definitions. Derive worker-to-project links from enabled project roles and current assignments. Show a project-only role under its project scope without inventing a shared definition. Identify inherited overrides on the affected project link.
- [x] Group instances under their worker role. Expand a role to reveal distinct instance nodes and their project connections. Collapse it to summarize counts by state on each worker-project link.
- [x] Animate each worker-project link according to the instance states in section 5. Keep configured links visible when idle. Remove temporary links once no active instances or unacknowledged failures remain. Preserve past assignments in history.

### Tasks
- [x] Support exactly one mode per submission in **New Task**. Record **Ask**, **Plan**, or **Task** with the run and preserve it through history, reconnection and recovery.
- [x] Enforce read-only project access for **Ask** and **Plan** across all workers. Block unsupported adapters and external changes in these modes. Only **Task** can execute changes within the reviewed scope and existing permissions.
- [x] Create a task with a description of the desired work.
- [x] Select the target project.
- [x] Type `@` in the **New Task** prompt in any mode to find and reference files from the selected project. Resolve them with the same rules as project references and keep paths relative to the project.
- [x] Paste images and attach files in the same prompt. Keep local copies in the flavor's private data until the run no longer needs them. Never copy attachments to the coordinator or history.
- [x] Show every referenced file, image and attachment in the review before sending. Block the launch if one is missing, changed, too large or unsupported by the selected agent or model, and name the item.
- [x] Select worker roles/instances and their agents and models, prefilled from project defaults.
- [x] Review the resolved configuration before starting.
- [ ] Track task and worker progress, results, and failures.
- [x] Support explicit cancellation; do not equate closing the UI with cancellation.

### Preflight and execution
- [x] Before launch, check project access, coordinator configuration, agent availability, authentication, model, required capabilities, and workspace conflicts. Report each check as passed, failed, or unverified with a reason. Block missing prerequisites and unresolved write conflicts.
- [ ] Enforce project and global capacity before starting workers. Isolate or serialize writes to the same workspace. Continue scheduling eligible work from other projects when a project is full.
- [ ] Track worker state separately from task outcome and session connectivity. Validate each transition against the lifecycle below.
- [ ] Distinguish completed, failed, cancelled, and interrupted workers. Mark a task successful only after all required workers and checks succeed.
- [ ] On cancellation, stop queued work, invalidate open requests, ask the backend to stop, and verify termination of owned processes and descendants. Report any unconfirmed stop and retain the workspace lock until safe.

| Worker state | Next step |
| --- | --- |
| Queued | Enter Starting when capacity and workspace access are available. |
| Starting | Enter Running when the backend confirms startup. |
| Running | Continue, wait for a request, back off, or finish. |
| Waiting Input / Waiting Approval | Return to Running when the backend resumes. Keep other outstanding requests visible. |
| Rate Limited / Retrying | Wait for the allowed retry time, then retry only if safe and within budget. |
| Interrupted | Reconcile with the backend before resuming. Otherwise keep the interruption visible. |
| Completed / Failed / Cancelled | End the attempt and invalidate its remaining requests. |

Any nonterminal attempt can fail, lose its session, or receive a cancellation request. Mark it Cancelled only after confirming that execution stopped.

#### Project capacity

- The runtime reserves one project slot per worker instance atomically before Starting, across all tasks, roles, and agents. A task with three instances can consume three slots. Never count a role definition, a queued instance, or an idle default as occupied.
- Keep the slot while an instance is running, waiting for input or approval, backing off, or stopping. Release it once when execution has ended. Reconcile uncertain sessions after a restart before reusing their slots. A retained failure indicator consumes no slot.
- Queue excess instances with the blocking reason. Recheck eligibility when capacity changes. Increasing a limit can admit queued work immediately. Lowering it never terminates existing workers and blocks new starts until usage drops below the new limit.

### Parallel orchestration

#### Plan and schedule
- [ ] Store a task as work items. Record each item's outcome, role, agent, model, write scope, checks and the items it waits for. Reject unknown items and cycles.
- [x] Start every ready item at once within the project and global limits. An item waits only for the items it names. Keep existing stages as a shortcut that adds the matching dependencies.
- [x] When an item fails or is cancelled, hold only the items that depend on it and continue the rest. Let the user retry the item, reassign it or cancel its dependents.
- [x] Let **Plan** propose work items for the user to edit and review. A proposal never starts work.
- [x] Show in the review how many workers can start together and why each remaining item waits. Point out overlapping write scopes and plans that run entirely in sequence.

#### Isolate workspaces
- [x] In Git projects, create one worktree and one branch per writing worker from a recorded base commit. Use `worktrees/<task>/<worker>` in the flavor's local data and `mandoor/<task>/<worker>` branches. Start an item that waits for others from the combined revision containing their results. Never use the coordinator or the user's own checkout. Include the worktrees and branches in the launch review.
- [x] Warn before launch when the project has uncommitted changes, because worktrees contain only committed files. Let the user stop and commit first or continue from the recorded commit. Never commit, stash or copy those changes automatically.
- [ ] Allow one writer at a time in projects without Git or without a commit. Apply the same rule to projects with submodules until their worktrees pass testing, because Git advises against multiple checkouts of a superproject.
- [ ] Give each worker its own temporary folder.
- [x] Report missing untracked files such as dependencies or local settings. Never copy credentials automatically.
- [x] Compare each finished item's changed files with its write scope. Block integration of unexpected changes until the user reviews them.
- [x] Remove a worktree only when it is clean and its commits are integrated. Otherwise keep and list it with its size and the reason. Never force removal without explicit approval.

#### Combine and verify
- [x] Merge finished items into the task branch `mandoor/<task>/combined` one at a time in dependency order. Run the affected checks after each merge. Skip repository hooks in Git commands that Mandoor runs.
- [ ] On a conflict or a failed combined check, keep the last good revision and create an integration assignment for one Developer instance. Never choose a side automatically.
- [ ] Run review and tests in parallel against the combined revision. An author of any included item, including an integrator, cannot approve it.
- [x] Tie the release decision to the combined commit. Leave pushing and merging into the project's own branches to the user.

#### Use native agent features
- [ ] Declare per adapter whether it supports subagents, its own worktrees, session resume and session fork. Enable a feature only after its permissions, cancellation and token reporting are verified.
- [ ] Allow native subagents for searches, reading and self-checks inside one assignment. They keep the worker's permissions and workspace, and their checks never count as independent review. Show their activity and usage where the adapter reports them.
- [ ] Keep Mandoor in control of worktrees. Turn off an agent's own worktree creation so each workspace has one owner.

#### Recover and measure
- [x] Record each worktree, branch, base commit and merge before and after the operation. After a restart, compare the records with Git before continuing. Never repeat a merge with an unknown outcome or delete an unrecognized worktree.
- [x] Show elapsed time, total worker time, waiting time, conflicts and token counts per task so users can compare parallel and sequential runs.

### Task monitoring and interactions
- [x] Show tasks across all projects in the sidebar views defined in section 5. Identify the project on each task row.
- [x] Update task lists and badge counts as the runtime reports changes. Count each task once per view, regardless of the number of workers or requests.
- [ ] Normalize prompts into approval, confirmation, single choice, multiple choice, text, clarification, authentication, or unknown. Use the backend's authentication flow and keep credentials out of prompts and history.
- [ ] Persist each request before displaying it. Record request, project, task, worker instance and session IDs, type, sanitized prompt and options, creation time, optional expiry, and status.
- [ ] Route replies through the runtime to the originating instance and session. Validate options, reject stale or duplicate replies, and show delivery errors. If delivery is uncertain, reconcile with the backend before resending.
- [ ] Suspend only the affected operation and dependent work. Continue draining all output streams and processing events for other workers.
- [ ] When a worker requests approval, block the requested action and show the project, task, worker, and proposed action alongside **Approve** and **Reject**.
- [x] Apply each decision only to the selected request. Rejecting a request prevents that action from running.
- [x] Cancel one worker by its instance and session ID without cancelling siblings. Hold its slot until the adapter confirms termination.
- [ ] Never infer approval from a timeout, generic confirmation, or unrecognized output. Surface unknown prompts for manual interaction when supported, otherwise show the blocker and recovery options.
- [x] Restore outstanding requests when the UI reconnects. Closing the UI leaves them pending.

### Task timeline
- [ ] Record who delegated each work item, to which role, agent, model and account, when, and why. Save the reason in the same journal write as the event, because it cannot be reconstructed later.
- [ ] Record the time and reason for every wait, start, request, answer, retry, reassignment, account switch, integration, conflict, cancellation, failure and completion. Link each handoff to the worker that received it.
- [x] Show where each reason came from, such as the user, a plan, a worker's report or a Mandoor rule. Show **No reason recorded** for older events. Never invent a reason or present a worker's claim as verified.
- [x] Keep entries append-only. A correction or retry adds an entry and leaves the earlier one readable.
- [x] Keep the full timeline readable after the task ends, after a restart and after its role, agent or project settings change.
- [ ] For projects with a history folder, add event times, roles, outcomes and the reasons Mandoor wrote to the task summary. Keep answers, text typed by users and worker messages in the local journal only.

### Supervision and recovery
- [x] Track runtime heartbeat, Codex process health and last CLI event separately. Warn after the configured idle interval. Silence alone must never trigger termination or a retry.
- [ ] Respect backend rate limits. Use bounded backoff for safe transient retries. Never replay an operation with uncertain side effects automatically.
- [ ] Drain stdout and stderr concurrently with bounded display buffers. Keep control events and input available during output bursts or UI disconnection.
- [ ] Persist state changes and ordered events together. Rebuild the task timeline, pending requests, and Dashboard from a consistent snapshot and subsequent events without double counting.

### Persistent sessions
- [x] Separate desktop UI from background execution runtime.
- [ ] Keep agent sessions, worker instances, and coordinator workflows alive when the UI closes, quits, crashes, or is forcibly killed (including `SIGKILL` on Unix). Continuity must work without a shutdown callback or a connected UI.
- [ ] The runtime owns backend processes, their I/O, and the coordinator's resolved instructions, queue, and progress. While the UI is absent, continue scheduling eligible work, collecting output, and recording events. Never stop the runtime for inactivity while work is running, queued, or waiting for a response.
- [ ] Keep pending input and approval requests blocked until explicitly answered or expired. Continue independent work. UI loss cannot grant permission or cancel a task.
- [ ] Reconnect to the same runtime and sessions on relaunch. Restore progress, output, pending requests, and work completed while away without starting a second coordinator, duplicating workers, or replaying submitted actions.
- [ ] Persist task state and available backend session identifiers.
- [ ] Distinguish active, interrupted, completed, failed, and cancelled sessions.
- [ ] Apply the recovery procedure below after a runtime crash, forced restart or unexpected power loss.

#### Recovery after unexpected power loss

- [ ] Save durable local checkpoints for task, coordinator stage, worker and backend session IDs, queued work, pending requests, workspace ownership and the last confirmed action. Persist intent before an external side effect and record the confirmed outcome separately.
- [ ] On the next runtime launch, validate the last complete checkpoint and replay subsequent committed events once. If state is incomplete or corrupt, preserve the evidence and show a recovery error. Never silently start from an empty history.
- [ ] Reconcile each session with its backend before resuming scheduling. Reattach to confirmed live work, offer **Resume** only where supported, and mark unknown outcomes **Interrupted** for user review. Preserve unresolved locks, reject stale replies and never replay an uncertain commit, approval, publication or other side effect.
- [ ] Show recovered, interrupted and blocked work in **Sessions** with the last confirmed step and available actions. Local work cannot progress while the machine is off.

### Task history
- [x] Support a local folder as the history destination.
- [ ] Keep history local by default. Require explicit opt-in for each project before exporting its history to a separate Git repository. Reject the coordinator checkout, its subdirectories, and its remote as history destinations. Never sync the runtime journal.
- [x] Store readable task summaries and structured metadata; log retention is configurable in a later iteration.
- [x] Preserve local history if a Git commit fails. Show the error and retry.
- [ ] Push history to a remote only after explicit approval. Preserve local history and show sync status on failure.
- [ ] Never commit credentials, secrets, or sensitive raw logs by default.

## 4. Proposed architecture

Keep the initial architecture small and modular:

- GPUI desktop client: presentation and user interaction.
- Background runtime: task lifecycle, worker execution, session ownership, and coordination.
- Agent adapters: normalize backend events and route responses to the correct session. Prefer native protocols or structured streams. Use a PTY only for backends that require terminal interaction.
- Storage: persistent local state, configuration loading, and history export/sync.

A per-flavor process owns task execution. The client exchanges JSON over a local AF_UNIX socket, using uds_windows on Windows. The initial event journal is stored in a private, atomically replaced JSON file and replayed on startup. Only the runtime writes this journal. Journal v2 checks the committed event count, CRC32 of the event array and ordered event IDs. It reads valid v1 history and upgrades on the next write. The runtime reserves a slot between approval intent and confirmation. A missing confirmation leaves an interrupted mock session for manual review. No uncommitted staging file is replayed.

### YAML configuration v1

- Use YAML for files users edit, including new configuration files. Keep runtime messages and the private event journal in JSON. Preserve Markdown for instructions, rules and worker roles.
- Store `settings.yaml` outside both repositories in the flavor's platform-specific settings directory. Use `schema_version: 1`, `coordinator.source` set to `local` or `git`, and an absolute `coordinator.path`. A `git` source also stores `coordinator.url`, and its path is the fetched copy. Both flavors may explicitly select the same checkout. See the [examples and platform paths](README.md#yaml-configuration).
- Optional `codex_cli` is the absolute machine-local executable path. Omit it to disable Codex. Optional `idle_warning_seconds` is a positive integer and defaults to 120. Never store login credentials in the manifest or in project settings.
- The shared checkout contains `coordinator.yaml` with `schema_version`, `name`, `instructions`, ordered `rules` paths, `workers_dir`, and an `agents` list. Resolve paths inside the selected root. The starter uses `agent.md`, `rules.md`, `SDLC.md`, `ORCHESTRATION.md` and `worker/*.md`. Further workflow documents may be referenced from instructions.
- Resolve each file in order of precedence from `.yaml` to `.yml` to legacy `.json`. If a file exists but cannot be validated, report the error and block new launches. Never fall back to a stale file after a parse failure. Save local selections atomically in YAML and keep existing `.yml` filenames. Reading a legacy file leaves it untouched. Only a maintainer editing the shared repository migrates its manifest.
- Discover roles from Markdown files directly in `workers_dir`. Use the filename stem as the stable ID and the first H1 as the display name. Treat renaming an ID as a reference change. Never hardcode role names or the number of roles in the UI.
- Agent profiles contain a unique `id`, `name`, supported `adapter` ID, and optional `model`. An empty array is valid for setup. Require a usable agent for execution. Keep executable paths and authentication machine-local. A new protocol requires its own adapter.

Resolve overridable fields from coordinator defaults, then project defaults, project worker settings, and finally explicit task assignments. Merge instructions in that order with clear source labels. Permissions remain subject to the most restrictive applicable policy. If an inherited role disappears, flag the missing reference and offer reassignment or conversion to a local role before starting new work.

Writing workers in Git projects use separate worktrees by default. Use one writer at a time when worktrees are unavailable. The runtime owns their creation, integration and removal. Read-only workers need no worktree unless they must run checks on a specific revision.

## 5. User interface

- Simple, compact, desktop-first UI using GPUI.
- Follow the existing Togok and Gitok local projects for visual language, typography, spacing, navigation, and interaction conventions.
- Use Togok's overview navigation and compact rows. Match Gitok's system palettes so all three apps share the same colors for equivalent controls and states.
- Prefer existing UI patterns and reusable components over new design abstractions.

### Form controls

- Use a searchable **single-select combobox** for each model field. List models for the selected agent. Show each model's icon beside its name in the list and keep both visible when the combobox is closed. Use a generic model icon if a dedicated icon is unavailable.
- Use a searchable **multi-select combobox** whenever a field accepts multiple values, including default worker roles and project references. Show selected items, allow individual removal and keep previous selections while filtering. Summarize long selections with a count.
- Use a labeled **toggle** for every editable boolean, such as **Worker enabled**. Show the current on/off state without relying on color. Explain unavailable settings. Keep an explicit choice for fields with three or more states, such as **Inherit**, **Require approval** and **Deny**.
- Provide visible keyboard focus and accessible names and states. Support arrow keys to navigate options, Enter to select, Escape to dismiss the list and Space to switch a focused toggle.

### New Task

Place a single-choice segmented control **Ask | Plan | Task** above one shared prompt. Keep the project and draft when switching modes. Show a short description and a primary action matching the selected mode.

| Mode | Result | Primary action |
| --- | --- | --- |
| Ask | Answer a question using permitted project context. Cite relevant files when useful. | **Ask** |
| Plan | Propose steps, affected areas, risks and acceptance checks. Stop after presenting the plan. | **Create plan** |
| Task | Review the scope, workers, agents, models and permissions, then run the applicable SDLC steps. | **Review task** → **Start task** |

Use project defaults and keep assignment details collapsed until needed. In **Task**, select roles in a multi-select combobox and use **Add instance** to repeat a role. Each instance keeps its own agent and model.

In **Edit assignments**, give each work item a write scope and choose what it **Waits for** in a multi-select combobox. An empty selection starts immediately. Show items that start together as one group, with the reason beside every waiting item. Task details show each item's branch, base commit, changed files and integration status, with an action to open its worktree.

Typing `@` opens a searchable list of files in the selected project below the prompt. Arrow keys move, Enter inserts the file and Escape closes the list and keeps the typed text. Show references, pasted images and attached files as removable items below the prompt, with a thumbnail for each image. Offer **Attach file** beside the prompt for files from any folder. Keep these items when switching modes. Changing the project keeps attachments and flags `@` references that do not exist in the new project.

Allow a user to carry an answer into **Plan** or a plan into **Task** as an editable draft. Switching modes or carrying context forward never starts work. Invalidate any previous launch review when the mode or scope changes.

### Task timeline

Show a **Timeline** in the details of every task, running or finished. **All Tasks** with its filters is the way to find older ones.

- Start with one bar per worker on a shared time axis. Distinguish waiting, working and waiting for the user with labels as well as color, so parallel work and delays are visible at a glance.
- List the events below in time order. Each row shows the local time, the worker, what happened and the reason in one sentence. Expand it for the exact date, the time since the previous event, the source of the reason and links to the request, result or combined revision.
- Filter by worker and by **Delegations**, **Decisions** and **Problems**. Group repeated progress messages so they do not hide important events.
- Follow new events only while the list is at its end. Otherwise keep the reading position and show how many events are new.
- Support keyboard navigation, screen reader labels and copying the visible entries as text.

#### Readability

Someone who did not watch the task should understand what happened, who did it and why without opening the raw log.

- Open with a one-sentence summary of the outcome or current state, the total time and anything waiting for the user.
- Write each event as a short plain sentence, such as **Tester #1 started**. Put the reason directly below it in muted text. Keep IDs, hashes, internal state names and raw output in the expanded details.
- Use the same layout for every row with the time on the left, then a status icon on a continuous vertical line, then the text. Align times in one column with fixed-width digits.
- Give delegations, decisions and failures more emphasis than routine progress. Use one icon and one color per kind of event, always with a text label.
- Separate days with a date heading. Show times in the system's time zone and format. Write durations as **12 min**, and label long quiet periods with their length and cause.
- Limit reasons to two lines until expanded. Never cut off a worker name, event or failure. Wrap text instead of scrolling sideways.
- At the minimum window width, keep the list complete and let only the bars scroll. Follow the system text size and both Gitok palettes.
- Show a clear message when there are no events yet, when a filter hides everything and when older reasons are missing.
- Keep hundreds of events quick to scan. Load them as the user scrolls, and offer **Jump to first problem** and **Jump to latest**.

Example with synthetic data

| Time | Worker | Event | Reason |
| --- | --- | --- | --- |
| 09:00 | Developer #1 | Delegated by the user | The API item has no dependencies. |
| 09:00 | Tester #1 | Delegated, waiting | Needs the result of Developer #1. |
| 09:12 | Developer #1 | Completed | All listed checks passed. |
| 09:12 | Tester #1 | Started | The result it waited for is available. |
| 09:20 | Tester #1 | Failed | One acceptance check did not pass. |
| 09:21 | Developer #2 | Delegated by the user | Fix the check that Tester #1 reported as failed. |

### Desktop status icon

| Platform | User-facing location |
| --- | --- |
| macOS | Menu bar status item |
| Windows | Notification area (system tray) |
| Linux | System tray on desktops supporting StatusNotifierItem (SNI) |

On macOS, use a monochrome shape of the mascot's helmet and door without the app icon's background tile. Use `assets/status.svg` for prod with a solid door and `assets/status-dev.svg` for dev with an outlined door. Mark it as a template image so macOS colors it to match the menu bar. Windows and Linux keep the color icon until a monochrome version can follow light and dark panels there.

Show the correct flavor's icon and app name. **Open** focuses the existing window or reopens it after close. **Quit UI** removes the icon and leaves active runtime sessions intact. Expose no project names or task content. If the desktop lacks a tray host, keep the main window usable and allow relaunch through the normal launcher.

### Sounds

Play a short sound when a task needs attention or ends, so the user can work in another app.

| Event | Sound | Default |
| --- | --- | --- |
| Need Approval, including a release decision | Two rising notes | On |
| Need Input | One soft questioning note | On |
| Task failed | Two low falling notes | On |
| Task finished | A short bright chime | On |
| Work interrupted or a worker lost its session | One muted low note | On |
| Account out of credit or quota | Same as Need Input | On |
| Task started, task cancelled or update available | A light tick | Off |

- Play sounds for the task, not for every worker. A worker that finishes or fails while others continue stays silent unless it needs the user.
- When several events arrive together, play only the most urgent one in the order of approval, input, failure, interruption and finish. Leave at least two seconds between sounds.
- Never replay sounds for past events after reopening the app. If requests are still waiting, play one sound in total.
- The desktop plays sounds while its window or status icon is open. After **Quit UI**, the background runtime stays silent.
- Add **Settings → Sounds** with a main toggle, a volume control, and a toggle and **Preview** for each event. Add **Mute sounds** to the status icon menu. Save these choices in the flavor's local `settings.yaml`.
- Offer an optional reminder for unanswered approvals and input, off by default. Stop it once the request closes.
- Follow the system output device and volume. Stay silent during Do Not Disturb or Focus where the system reports it. A missing or busy audio device never delays or fails a task.
- Keep each sound under one second and bundle it with the app. Use original or properly licensed audio and record its source. Never speak project names or task content.
- A sound never replaces the visible status, badge or label.

### System theme

- Use **Gitok Light** and **Gitok Dark** from [the bundled palette](assets/gitok.yaml). Keep backgrounds, panels, sidebar states, text, borders, buttons, focus rings, and status colors aligned with Gitok. Reserve violet for Mandoor's **Need Approval** state.
- Both dev and prod must follow the operating system's light or dark appearance from the first frame. The system controls the mode. Do not offer an app-level override.
- Apply system changes immediately in all open windows, including automatic day/night changes. Preserve the current view, selection, and unsaved input.
- Use the active theme across the sidebar, Dashboard graph, forms, dialogs, and status badges. Keep text, icons, and status indicators legible in both modes.

### Sidebar

Place **New Task** at the top and **Dashboard** as the default landing view. Follow with the **Tasks** group in this order.

| Menu | Tasks shown |
| --- | --- |
| All Tasks | All tasks across projects, with filters for every status, including interrupted and cancelled. |
| Running | Tasks executing without outstanding user requests. |
| Need Approval | Tasks with at least one pending approval, even if another worker is still running. |
| Need Input | Tasks awaiting information, a selection, sign-in, or manual interaction. |
| Failed | Tasks that ended in failure. |
| Finished | Tasks that completed successfully. |

Show live task counts beside the five status menus. Highlight **Need Approval** and **Need Input** when nonempty. A task awaiting both appears once in each queue. Recompute membership after each response. Count distinct task IDs for totals.

Each request shows the project, task, worker instance, agent, elapsed wait, and relevant controls. Use choices or free text as appropriate. Show which workers are still running alongside blocked workers.

Below **Tasks**, group **Projects**, **Sessions**, **Coordinator**, **Agents**, and **Workers** under **Management**. Place **Settings** at the bottom.

In **Projects → Edit → Max Workers**, show current usage, queued count, and the inherited default. Warn when lowering the limit below current usage. Show the same capacity in the task creation review.

### Settings → Updates

Show the installed version and **Check for Updates**. When a newer compatible release is available, mark **Settings** in the sidebar and show the target version, release notes, **Update Now**, and **Later**. Choosing **Later** leaves the update available in Settings. Show progress during checks and installation, disable duplicate actions, and distinguish an up-to-date result from a failed check with **Retry**.

### Project settings → Workers & Capabilities

1. **Project context** holds shared conventions, special handling, and selected reference files for this project.
2. **Workers** lists inherited, customized, and local roles with their enabled state and agent/model assignments. Provide **Add Worker**, **Customize**, **Duplicate**, **Reset to inherited**, and **Remove** where applicable. Removing a local role shows affected assignments first. Disabling an inherited role hides it only in this project.
3. **Capabilities** shows the selected worker's effective capabilities, their source, and why a setting is unavailable. For operations the adapter can enforce, allow a project or worker to require approval or deny the operation. Block launch if a required restriction cannot be enforced.
4. **Preview** shows the exact resolved instructions, references, agent, model, and restrictions before saving or starting a task. Task creation offers only enabled roles belonging to the selected project.

For example, Web can customize Tester to use browser fixtures and add a local Accessibility Reviewer. API can keep the inherited Tester and add instructions for contract tests. Neither project receives the other's prompts or reference files. Both local and inherited instances count toward their own project's Max Workers.

### Dashboard

Show the same live task counts as the sidebar. Selecting a count opens the matching task list. Offer setup when the coordinator or first project is missing and mark stale data during disconnection.

- **Overview** is the default. Show one compact row per project with worker counts by status and occupied slots against **Max Workers**. Prioritize approvals, input, failures and interruptions. Group idle projects behind a disclosure while work is active. Expand a project to open individual workers or project settings.
- **Network** shows roles connected by project configuration or live assignments, including failures awaiting acknowledgement. Keep the full role catalog in **Workers**. Run graph animations only while **Network** is visible.

Example with shared workers and projects

```mermaid
flowchart LR
    C[Coordinator] --> D[Developer]
    C --> R[Reviewer]
    C --> T[Tester]
    D --> A[API]
    D --> B[Web]
    R --> A
    R -.-> B
    R --> P[Mobile]
    T --> B
    T -.-> P
```

- Label node types and provide a legend. Solid project links show active assignments or failures awaiting review. Dashed links show idle defaults or queued work. Keep status markers individually selectable where lines cross.
- Select a coordinator, worker, or project to highlight its connected paths. A worker reveals every linked project. A project reveals its workers and their coordinator. Only draw relationships recorded in configuration or runtime state.
- Select a worker-project link to inspect its instances, agents, tasks, and pending requests. Open a specific task or request directly from the details.
- Support pan, zoom, and fit to view. Keep the selection and node positions stable during status updates. Use icons or labels alongside color for pending input and approvals.

#### Expanded roles and project capacity

- Expand **Tester** to reveal one node per instance between the role and its projects. For example, Tester #1 and #2 may both connect to Web while Tester #3 connects to API. A worker instance belongs to one task and one project. Selecting it opens its task, session, agent, and outstanding requests.
- Display occupied slots, effective maximum, and queue length on each project node across all roles, even when a single role is selected. Provide a shortcut to the project's Max Workers setting.
- Give queued instances a static clock and a reason. Keep them visually distinct from active workers and idle defaults. Preserve the expanded role and selected instance as events arrive.

#### Graph status animations

Animate the affected instance-to-project link when expanded and its role-to-project summary when collapsed. Keep coordinator links, idle defaults, and node positions stationary. Include a distinct symbol and text label for each state.

| State | Animation | When it stops |
| --- | --- | --- |
| Running | A green dot travels from worker to project along the link. | The instance stops running, including while it waits for a response. |
| Failed | A red ring expands slowly around a fixed cross. | The user acknowledges the failure on the graph or retries that attempt. Keep the failure in history. |
| Need Input | An amber question mark gently moves up and down. | The last input request for that instance closes. |
| Need Approval | A violet shield emits two gentle ripples followed by a pause. | The last approval request for that instance closes. |

- Drive changes from runtime events. When several instances share a link, keep each distinct state visible with its count. Only running instances contribute to the moving dot.
- Acknowledging a failure dismisses its activity indicator in both Dashboard views. It cannot change the task outcome, approve an action, or start a retry.
- Avoid flashing. Respect the system's reduced motion preference and provide a pause control. Keep static symbols and labels visible with motion disabled. Suspend animation when the Dashboard is hidden or disconnected and reconcile state before resuming.

## 6. Engineering principles

Apply KISS, YAGNI, DRY, SOLID, separation of concerns, and least privilege pragmatically.

- Prefer the simplest working implementation that meets current requirements.
- Apply the [Ponytail](https://github.com/DietrichGebert/ponytail) approach across roles. Check existing features, configuration, platform APIs and installed tools first. Scale effort to risk. Keep validation, security, accessibility, recovery and required checks intact. No plugin is mandatory.
- Avoid speculative abstractions, unnecessary crates, frameworks, services, and dependencies.
- Extract reusable logic when duplication is meaningful, not merely visually similar.
- Keep responsibilities clear; use traits at genuine integration boundaries.
- Prefer explicit data flow, typed errors, and small cohesive modules.
- Do not refactor unrelated code or add features outside task scope.
- Test critical behavior, especially session persistence, configuration resolution, and task lifecycle.
- Never report a task as successful when required checks failed or were not run; record actual verification results.
- Require explicit approval for destructive operations and sensitive external actions.

## 7. Proposed implementation sequence

### Phase 1 — Foundation
- [x] Apply searchable multi-select controls and labeled switches to project and assignment forms. Test keyboard operation in both macOS palettes.
- [x] Reach and activate every sidebar link, button and form control with the keyboard on macOS. Keep Tab from being trapped in multiline fields.
- [ ] Check visible keyboard focus, file selection and state readability in both themes on each native desktop.
- [x] Build the three **New Task** modes with the mock adapter. Test draft preservation, read-only behavior and explicit launch.
- [x] Verify the full answer-to-plan-to-task flow through the desktop, including edits before review.
- [x] Load the 12 starter roles and their shared SDLC and independence instructions in dev and prod.
- [ ] Verify status icon appearance, open, close and quit behavior in both flavors on each native desktop, including Linux without a tray host.
- [x] Simulate sudden power loss with the mock adapter. Restore durable checkpoints and test incomplete writes, pending approvals, queue order and duplicate prevention.
- [x] Set up dev and prod identities, separate data directories and runtime endpoints, and package the chosen face-and-door icon pair with the first build.
- [ ] Enforce tag and version matching, Developer ID signing, Apple notarization, stapling, and Gatekeeper checks before the first macOS release.
- [ ] Build startup and manual version checks and the user-triggered update flow in **Settings → Updates**. Test an upgrade between two tagged builds.
- [x] Verify UI patterns against Togok and Gitok and establish the Rust/GPUI shell, background runtime, and local IPC.
- [ ] Verify forced UI termination and reconnection with mock sessions on macOS, Windows, and Linux.
- [ ] Verify system theme synchronization at startup and during live appearance changes in both flavors on every supported desktop OS.
- [x] Define domain IDs, worker state transitions, adapter capabilities, interaction requests and responses, and event ordering.
- [x] Implement the version 1 settings and coordinator loaders, role discovery, agent profile validation, project defaults, persistent state, and event replay.
- [x] Use YAML for app settings, the coordinator manifest and the bundled palette. Verify compatibility with legacy settings and manifests.
- [x] Test project registration and persistence with a standalone repository, a monorepo, and a parent repository with Git submodules.
- [x] Implement project-scoped workers, context resolution, capability restrictions, and the Workers & Capabilities editor with an effective configuration preview.
- [x] Build a deterministic mock agent that can request input, flood output, pause, rate limit, disconnect, and crash.
- [x] Build the sidebar, cross-project queues, and Dashboard graph against mock runtime events.
- [x] Add expandable worker roles, project capacity settings, slot accounting, and queued instance indicators.
- [x] Implement and test the four graph animations, failure acknowledgement, and reduced motion during mock state changes.

### Phase 2 — Execution
- [x] Add `@` file references, pasted images and attached files to the **New Task** prompt in all three modes on the mock.
- [ ] Enable attachments for each real adapter after verifying its CLI support. Codex currently receives `@` text references only.
- [x] Implement reviewed Codex CLI Ask and Plan with preflight, monitored processes and bounded JSONL. Exercise the adapter with an isolated CLI fixture.
- [ ] Verify live Codex sessions with synthetic context and explicit provider consent. Record CLI version, platform and results without capturing private prompts or credentials.
- [ ] Verify each real adapter enforces the selected mode through launch and recovery before enabling that mode.
- [ ] Test cold-start recovery for each real backend. Verify reconnection, supported resume, interrupted sessions, uncertain side effects and workspace locks.
- [ ] Implement task creation, preflight, concurrency limits, and workspace protection before enabling concurrent writes.
- [ ] Integrate one real adapter end-to-end with streaming, input, approvals, supervision, cancellation, and recovery.
- [ ] Require each real adapter to pass the forced UI termination test before declaring it supported. Verify the same live backend session continues producing output without a UI.
- [ ] Verify dashboard updates, request delivery, and recovery across UI reconnection and runtime restarts.

### Phase 3 — Parallel multi-agent orchestration

This phase delivers Mandoor's main advantage. Complete the steps in order, since each one relies on the previous. Steps 1–5 need no live provider.

- [x] **Step 1, scheduling.** Replace stage-wide waits with dependencies between work items on the mock. Keep stages as a shortcut, read older journals, persist handoffs across restarts and prevent self-approval.
- [x] **Step 2, worktrees.** Create, recover and clean up worktrees in disposable repositories, using a local fixture that writes files. Cover uncommitted changes, projects without Git and submodules. Allow parallel writers in the workspace launch check only after these tests pass.
- [ ] **Step 3, integration.** Combine items on the task branch, route conflicts to a Developer instance, verify the combined revision and tie release decisions to its commit.
- [ ] **Step 4, timeline.** Show when and why each work item was delegated, waited, ran and ended, for current and past tasks. Record reasons as steps 1–3 add their events, then build the view on the mock. Check the layout against the readability rules before calling this step done. Read older journals without reasons.
- [x] **Step 5, planning.** Turn a **Plan** result into editable work items with write scopes and dependencies. Show the parallel groups and waiting reasons in the review.
- [ ] **Step 6, first real adapter.** Let Codex run **Task** in its own worktree after the Phase 2 checks for writes, approvals and recovery pass. Start with two writers in a disposable project.
- [ ] **Step 7, mixed agents.** Add a second adapter and run both on one task, including multiple instances of the same role and workers across projects. Enable native subagents per adapter after verification.
- [ ] **Step 8, evidence.** Run the same set of sample tasks sequentially and in parallel. Record elapsed time, tokens, conflicts and defects before making any speed claim.
- [ ] Support multiple accounts per provider and switching when credit or quota runs out. Start with Codex, then Cursor and later adapters. Verify isolated sign-ins, quota detection and recovery with CLI fixtures before any live account.
- [ ] Verify workspace isolation, concurrency limits, and mixed approval and input queues under load.

### Phase 4 — Configuration and history
- [x] Implement Git-backed coordinator configuration and verify that fetching updates never exports local project data.
- [ ] Complete custom agent profile and worker management, including dependency checks on removal.
- [x] Save opt-in task summaries to a local folder and reject the coordinator's checkouts.
- [x] Commit task summaries locally with per-project consent and checks that exclude the coordinator and project repositories.
- [ ] Push committed history with separate explicit approval.
- [ ] Complete compact management views and failure handling.

### Phase 5 — Sounds and status icon

This phase depends on no later work and can run on the mock at any time.

- [ ] Use the monochrome mascot in the macOS menu bar for both flavors. Check it in light and dark menu bars, on a selected item and on Retina and standard displays.
- [ ] Create the sound set for approval, input, failure, finish and interruption. Confirm that people can tell them apart without looking.
- [ ] Play sounds from runtime events with the priority, grouping and minimum gap above. Test the selection logic without an audio device.
- [ ] Add **Settings → Sounds**, **Preview** and **Mute sounds**. Keep the choices across restarts and separate for dev and prod.
- [ ] Verify playback, volume, a missing audio device and Do Not Disturb on each native desktop.
- [ ] Add a monochrome status icon that follows light and dark panels on Windows and Linux.

### Later candidates

- P1: desktop notifications, usage monitoring and user-initiated retry where supported.
- P2: task templates and scheduling.

## 8. Acceptance criteria

- Verify all 12 starter roles inherit the shared instructions. A small fix avoids unrelated stages. A self-review, missing required test, changed artifact or stale approval cannot authorize release.
- Close the last window and reopen it from the desktop status icon. Repeated **Open** actions leave one window. **Quit UI** removes the icon without losing pending work. Verify both flavors and the no-tray fallback.
- Simulate an abrupt shutdown before and after checkpoint writes and between a side effect and its acknowledgement. Restart twice. Verify stable IDs, preserved ordering, valid pending requests and no duplicate sessions, slot reservations, commits or approvals. Unsupported recovery remains **Interrupted** with an explanation.

- On a mock run, trigger approval, input, failure and finish. Each plays its own sound once. Two approvals and a finish at the same moment play only the approval sound. A task with four workers plays one finish sound at the end.
- Close the window, let a request arrive and hear one sound. Reopen the app after several tasks ended and hear no replay. Mute from the status icon, restart and verify that sounds stay off in this flavor only. Without an audio device, tasks continue normally.
- View the macOS menu bar in light and dark modes. Both flavors show the mascot without a background tile, match the other menu bar icons and remain distinguishable from each other.
- Install and launch dev and prod side by side. Verify the correct app names and icons, independent settings and history, and that each client controls only its own worker sessions.
- Verify the first distributed macOS app passes `codesign --verify --strict`, `xcrun stapler validate`, and `spctl --assess --type execute` after unpacking. A mismatched tag or failed signing or notarization check blocks publication.
- From `v1.9.0`, both startup and manual checks offer `v1.10.0` over `v1.9.9`. Ignore a newer draft, prerelease, or wrong-flavor asset. Never offer a downgrade. An offline launch remains usable and allows retry.
- **Later** downloads nothing. **Update Now** installs the verified release and preserves settings and active sessions. A tampered or incorrectly signed download leaves the installed app usable.
- A user can register a coordinator from either a local folder or Git repository.
- Register a private project, inherit a role from a public coordinator, customize it, run a task, and remove the project. Verify the coordinator's files, index, and commit remain unchanged throughout. A clean Mandoor profile using that coordinator sees no project or task from the first profile.
- With Git history enabled for another project, verify a private project's data stays local. Reject attempts to use the coordinator as the history destination, including through another checkout of the same remote.
- On this Mac, the local settings select the existing checkout. On a clean machine, the user can select a different path or repository without changing application source or shared files.
- Verify that a legacy selection saved as YAML retains custom settings and points to the same coordinator. Reject duplicate keys and invalid versions. Preserve rule order and quoted model IDs. Reloading or changing local settings must leave the shared checkout untouched.
- A coordinator with no starter roles and a different set of agent profiles loads successfully. Adding another role or editing a profile updates available assignments without a rebuild. Removing a referenced role surfaces affected defaults and preserves running sessions.
- Register a standalone repository, a monorepo with two modules, and a parent repository with two Git submodules. After reopening the app, verify that exactly three projects remain, each with its own default agents, models, workers, and **Max Workers** limit.
- Using only the keyboard, select two roles, filter the combobox, remove one and verify the other remains. Toggle a worker off and on. Save and reopen the project to verify the selected roles and enabled states.
- In project defaults, worker settings and **New Task**, filter models by name and select one with the keyboard. Verify that the icon and name match in the list and the closed field. Repeat with a model that uses the generic icon.
- Switch between **Ask**, **Plan** and **Task** with a draft open. Verify exactly one active mode, unchanged prompt and project, and no implicit launch. Ask returns an answer and Plan returns a plan. Neither can change project files or external systems, including after recovery.
- In each mode, type `@`, filter and insert a project file with only the keyboard, paste an image and attach a file. Verify all three appear in the review, survive a mode switch and reach only the assigned workers. Removing one excludes it. A path or link leading outside the project cannot be referenced with `@`. Pasting plain text still inserts text, and an `@` in an email address adds no reference.
- Carry a plan into **Task**, edit it and assign two instances of one role. Verify only **Start task** after review launches execution, once, with the reviewed configuration. Show the original mode in history.
- Multiple agents and multiple workers per agent can execute under the runtime.
- Run a task with items A and B, C waiting for A, and D waiting for B and C, with enough free slots. A and B start together. C starts once A is integrated, even if B is still running, and its worktree contains A's change. D starts last. If B fails, C still finishes and D never starts. Restarting the runtime midway preserves this order without starting an item twice.
- Open the timeline of that task. It shows when each item was delegated, to whom, why C and D waited and what let them start. The times match the journal and overlapping bars match the workers that ran together.
- Ask someone who did not watch a finished task to use only its timeline. Within one minute they can say who did what, what ran in parallel, why work waited and what went wrong. Repeat with 20 workers and 500 events, at the minimum window width, with large text and in both palettes. No text is cut off without a way to read it.
- Fail an item, retry it, restart the runtime and then rename its role. Both attempts remain readable with their original role name, times and reasons. A task from an older journal opens and shows **No reason recorded** where needed.
- Reject a dependency cycle before launch. A review of independent items shows them starting together. Every other item shows what it waits for.
- Two writers change different files in one repository at the same time. Each works in its own worktree and the user's checkout, index, current branch and uncommitted files stay unchanged. The task branch contains both changes and passes the combined checks.
- Two writers change the same line. Integration stops at the last good revision and opens one integration assignment. Nobody who authored an included change can approve the result.
- Launch with uncommitted changes and verify the warning. In a project without Git or with submodules, writers run one at a time. A worker that changes a file outside its write scope cannot be integrated without the user's review.
- Stop the runtime during worktree creation, a merge and cleanup. After each restart, no merge is repeated, no unintegrated commit or dirty worktree is removed, and unclear states ask the user.
- Register two accounts for one provider and exhaust the first. Affected work stops with a quota reason, other accounts keep running, and switching starts one new reviewed attempt on the second account. After a restart, each session still shows the account it used. Signing out of one account leaves the other signed in.
- Running, Need Approval, Need Input, Failed, and Finished show matching tasks from multiple projects. Dashboard and sidebar counts match the lists without a manual refresh.
- With 12 roles and only two connected, verify **Overview** opens first, puts pending approvals above running work and lets users reveal idle projects. Expand a project and open the intended worker. **Network** shows only the two connected roles. Switching views leaves requests and capacity unchanged.
- With one worker assigned to two projects and two workers assigned to one project, selecting either side highlights the correct paths. Two instances on one link remain individually accessible. After the last instance ends and any failures are acknowledged, restore the idle default or remove the temporary link.
- Expanding Tester shows separate assignments and statuses for each instance. Collapsing restores the per-project totals. Neither action changes the project slot counts.
- Selecting a waiting instance on the graph opens the correct request. A task awaiting both input and approval clears only the queue whose last request was resolved.
- A task with two pending requests appears once in Need Approval and stays there after one decision. Each action requires its own approval, and rejected actions never run.
- Reopening the UI restores pending requests and current counts. Interrupted and cancelled tasks remain accessible through All Tasks filters.
- Force-kill only the UI while one worker is running, one is queued at capacity, and two await input and approval. Leave all clients disconnected past the idle timeout. Verify the original runtime completes the running work and starts the queued worker under the same coordinator workflow. Reopen the UI and verify unchanged session and request IDs, progress recorded while away, and no duplicate execution. Answer each pending request exactly once.
- Separately terminate the runtime. On restart, reconcile backend sessions and mark any unverifiable work **Interrupted**. Never infer success or silently repeat an action.
- History stays local unless the user explicitly enables synchronization for that project to a separate Git repository.
- New worker roles can be configured without changing the application source.
- Customize Tester and add a local role in Web. After reopening the app, verify that API and the coordinator files are unchanged, Web task creation shows the local role, and resetting Tester restores inheritance without deleting local roles.
- Verify that two projects can use the same local role name without sharing settings or merging graph nodes. Mock sessions receive only their own effective context. Disabled roles cannot start new tasks, and editing a role does not alter an active session.
- Restrict an operation in Web and try to enable it in a task override. The effective preview and runtime both enforce the restriction. A backend unable to enforce it fails preflight with a clear reason.
- The UI follows verified Togok/Gitok conventions and remains compact.
- Launch dev and prod in both light and dark system modes. With a form draft open, switch the system appearance in both directions. Verify that all open windows update without a restart, the draft and selection survive, and Dashboard labels and status badges remain readable.

### Read-only Codex acceptance

- Use a temporary data directory, synthetic coordinator, one reviewer and one disposable project. Keep the worker limit at one. Use a single reference that says “The example retry limit is three.” Check the entire resolved context before consenting to a live run.
- Ask for the retry limit and its source. Verify that editing the file after review blocks submission. Repeat after review and confirm that the answer cites the supplied limit. Carry the answer into Plan and request tests for the limit. Confirm no file changes or implicit Task launch.
- Record the platform, CLI version, sign-in check and provider outcome. Verify a quiet run remains cancellable. Check thread IDs across UI reconnect, one-slot recovery and no automatic replay after runtime loss. Use the isolated CLI fixture for deterministic failure injection.

### Foundation checks with the mock agent

- Display Running, Failed, Need Input, and Need Approval simultaneously. Switching one instance from Running to Need Input, then back to Running, replaces only its indicator without moving nodes or clearing selection.
- On a shared link, acknowledging one failure leaves other running and waiting indicators intact. A failed temporary link stays visible until acknowledged or retried. Verify all four states remain identifiable with motion disabled.
- With ten workers running, five can request input simultaneously while the other five make progress. Replies sent in reverse order reach only their intended sessions. Duplicate, expired, cancelled, and previous-session replies are rejected.
- A quiet healthy worker survives the idle warning. Another worker flooding stdout and stderr cannot block input or exhaust the display buffer. Unknown prompts remain visible and never approve an action.
- Disconnecting the UI mid-request and replaying events restores one request and accurate counts. A backend crash marks unrecoverable work interrupted without replaying a side effect.
- Preflight catches missing capabilities and invalid configuration versions. Excess work queues at the configured limit. Conflicting writers cannot edit the same workspace concurrently.
- Set Web to two slots and API to one. With a Web developer running and a Web tester awaiting approval, a third Web instance queues while an API worker starts. A terminal Web worker frees exactly one slot even if its final event is replayed.
- Reject zero, negative, and fractional limits. Verify inheritance and persistence across restart. Lower a limit below usage without cancelling workers, then raise it and admit eligible queued work without exceeding global capacity.
- Cancelling a worker closes its pending requests, stops its owned processes, and leaves unrelated sessions running.

## 9. Open decisions

- How to coordinate tasks that span multiple repositories, including Git submodules. Modules in one repository use ordinary worktrees.
- Whether each CLI can commit inside a linked worktree under its sandbox. If not, the runtime commits the worker's reviewed changes.
- How a worker prepares dependencies in a new worktree without an expensive full install, and which build caches are safe to share.
- Whether global and project worker limits need to account for CPU, memory and provider rate limits.
- Minimum supported OS versions and distribution channels.
- Initial supported agent CLIs and model discovery mechanisms.
- Future coordinator schema migrations and optional workflow extensions.
- Whether account switching stays manual or may follow a user-defined order, how each CLI isolates sign-ins, and what each provider's terms allow for multiple accounts.
- Whether `@` should offer files ignored by Git, and how adapters without image support should handle images.
- Journal compaction and background process supervision for external agents.
- Default concurrency limits and timeouts.
- Git authentication, synchronization policy, conflict handling, and history format.
- Permissions and approval policy.

## 10. Specification maintenance

- NEXT.md is the evolving source of planned product requirements and implementation direction.
- Add new requirements as they are agreed; update affected sections and acceptance criteria.
- Keep proposed decisions distinguishable from confirmed requirements.
- Mark checklist items complete only after implementation and verification.
- Do not implement speculative future features solely because they appear as open decisions.

### Changelog

- 2027-01-01 — v0.36 lets the user move failed work to another role.

- 2027-01-01 — v0.35 warns before launch about ignored files that worktrees lack.

- 2027-01-01 — v0.34 turns a Plan result into editable work items.

- 2027-01-01 — v0.33 adds totals per task and puts the timeline into history summaries.

- 2027-01-01 — v0.32 adds an optional project check after each merge and undoes merges that do not pass.

- 2027-01-01 — v0.31 adds write scopes, overlap warnings and consent for changes outside a scope.

- 2027-01-01 — v0.30 adds the task timeline with saved reasons, worker bars and filters.

- 2027-01-01 — v0.29 replaces stage-wide waits with named dependencies and retries, and adds worktrees, combined branches and crash recovery for the mock's Edit scenario.

- 2027-01-01 — v0.28 adds readability rules and a reading test for the task timeline.

- 2027-01-01 — v0.27 plans a readable timeline for every task with delegation times, history and reasons as Phase 3 step 4. Later Phase 3 steps move down by one.

- 2027-01-01 — v0.26 plans task sounds with per-event settings in the new Phase 5 and switches the macOS menu bar to a monochrome mascot without a background tile.

- 2027-01-01 — v0.25 adds `@` file references, pasted images and attachments in New Task, and keeps desktop tests working behind other windows.

- 2027-01-01 — v0.24 makes parallel orchestration Mandoor's main advantage. Phase 3 now covers work item dependencies, a Git worktree per writing worker, integration, native subagents and measured comparisons. The starter coordinator adds `ORCHESTRATION.md` and parallel role instructions.

- 2027-01-01 — v0.23 plans `@` project file references, pasted images and file attachments in New Task.

- 2027-01-01 — v0.22 plans multiple accounts per provider with switching when credit or quota runs out. Adds sequential stages, handoffs and release decisions on the mock.

- 2027-01-01 — v0.21 specifies searchable model comboboxes with icons for both the options and the selected model.

- 2027-01-01 — v0.20 adds complete launch checks, coordinator relocation, Git-backed coordinators, missing reference reports, opt-in local task summaries with optional Git commits, and keyboard access to all controls.

- 2027-01-01 — v0.19 adds searchable form controls, independent repeated assignments, a desktop carry-forward test and a read-only Codex CLI preview with process supervision.

- 2027-01-01 — v0.18 defines Ask, Plan and Task in New Task, standardizes multi-select comboboxes and boolean toggles, and makes the compact Dashboard overview the default.

- 2027-01-01 — v0.17 added mock recovery after abrupt runtime loss, separate approval intent and outcome records, release discovery and the gated macOS installer.

- 2027-01-01 — v0.16: Adopted the 12-role SDLC, independent verification and proportional effort. Added desktop status icons and phased recovery after power loss.

- 2027-01-01 — v0.15: Added native continuity tests, graph indicators, worker permission previews, reviewed launch validation and macOS release checks.
- 2027-01-01 — v0.14: Adopted YAML for editable configuration in Mandoor and mandoor-coordinator. Kept legacy JSON readable during migration.

- 2027-01-01 — v0.13: Defined local project registration, one-way use of public coordinator configuration, and separate opt-in Git history per project.
- 2027-01-01 — v0.12: Made continuity after forced UI termination a core requirement for agents, workers, and coordinator workflows. Adopted Gitok's system palettes.
- 2027-01-01 — v0.11: Added the multiplatform desktop foundation, verified mock execution and project persistence, and required both flavors to follow the system theme at launch and during appearance changes.
- 2027-01-01 — v0.10: Clarified project registration for single repositories, monorepos, and parent repositories with Git submodules.
- 2027-01-01 — v0.9: Added stable release tags, startup and manual version checks, user-triggered updates, and Apple notarization from the first macOS distribution build to Phase 1.
- 2027-01-01 — v0.8: Added per-project worker customization, context, capability restrictions, and effective settings preview to Phase 1.
- 2027-01-01 — v0.7: Defined isolated dev and prod flavors and selected the smiling door with a foreman's helmet for both icons.
- 2027-01-01 — v0.6: Defined the starter coordinator repository, machine-local selection, and editable agent profiles and worker roles.
- 2027-01-01 — v0.5: Added expandable worker instances, per-project Max Workers, and queue and capacity checks.
- 2027-01-01 — v0.4: Added state-specific Dashboard animations, failure visibility, and reduced motion checks.
- 2027-01-01 — v0.3: Added the Dashboard network graph, Need Input queue, runtime safeguards, mock agent checks, and a four-phase roadmap.
- 2027-01-01 — v0.2: Added cross-project sidebar views, live task counts, and per-request approval controls.
- 2027-01-01 — v0.1: Initial requirements for coordinator, projects, agents, workers, persistent sessions, task history, task creation, Rust/GPUI, and engineering principles.
