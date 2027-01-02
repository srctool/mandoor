# NEXT — Agent Coordinator

> Living specification · v0.173 · 2027-01-02 · [Development checkpoint](CHECKPOINT.md) · [Changelog](CHANGELOGS.md)

## 1. Objective

Build a lightweight desktop application in Rust and GPUI to coordinate multiple AI coding agents and workers across multiple projects, with persistent execution and configurable local or Git-backed configuration and history.

Serve both people trying vibe coding for the first time and developers coordinating multiple agents. Start with a [guided workflow](#guided-workflow) from an idea to a result the user can try. Reveal advanced controls on demand. Both experiences share one draft, runtime, permission policy, verification process and history.

**Parallel orchestration** is a core advantage of Mandoor. One task becomes several work items that agents complete at the same time in separate Git worktrees. Mandoor combines the results and verifies the combined revision. Sequential work is the exception and always shows its reason.

**Dynamic handoff between agents** is another core advantage planned for Mandoor. If an agent reaches its quota, becomes unavailable or another agent is better suited to the next step, the user can move the same work item to a different agent. The receiving agent picks up from the last verified checkpoint with the relevant context, so the user can continue without restating the brief or repeating completed work.

**Project Memory** will let users carry decisions across tasks and sessions. Mandoor will look up relevant project knowledge first, so users can avoid repeating the same brief and agents can focus on the files that need checking.

**[Prepare before execution](#prepare-before-execution) (proposed)** lets a user describe an outcome and review how Mandoor will divide the work, what each agent needs and how the team will prove the result. If a check fails, Mandoor can trace it back to the responsible assignment.

**[Live Task Steering](#live-task-steering)** will let users add context or redirect work while a task runs, even when no worker has asked a question. Users can see who received each update and which results need another check.

**[Starter coordinator](#starter-coordinator)** will let a team reuse specialist roles, skills and workflows across projects. Mandoor will show why it recommends each assignment and let users simulate the plan before spending provider quota.

**[Worker hierarchy](#worker-hierarchy)** will let users browse roles from general to specialized, see where instructions come from and use a prompt to improve a role or create a specialization for one project.

**[Remote access from a phone](#remote-access-from-a-phone)** is a low priority for Phase 7. Users will be able to monitor work, answer requests and steer workers from a mobile browser while the computer runs the agents.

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
- **Worker specialization:** an optional child role that inherits instructions from its parent and adds expertise for a domain, platform or technology. Selecting it creates one worker instance for the assignment.
- **Skill:** reusable instructions and checks for a technique. A worker can use several skills in one assignment without starting more workers.
- **Workflow preset:** an editable starting plan for a type of task. It names roles, dependencies, expected outputs and checks independently of the agent or model.
- **Mandoor runtime:** the process that resolves coordinator definitions against project settings, enforces permissions, schedules work and verifies outcomes.
- **Worker instance:** one assignment of a worker to a task, with its own identity, agent, model, instructions, execution state, and session.
- **Task:** one user-defined objective for a selected project, assigned to one or more workers with chosen agents and models. Its mode determines whether the result is an answer, a plan, or executed work.
- **Work item:** one independently checkable part of a task, with an owner role, a write scope, checks and the items it waits for. Each attempt runs in one worker instance.
- **Workspace:** the folder a worker instance uses. A writing worker in a Git project gets its own worktree and branch. Otherwise one writer at a time uses the project folder.
- **Task branch:** the Mandoor-owned branch where finished work items are combined and verified. The user decides whether to merge it into the project's own branches.
- **Session:** persistent execution context for a worker instance, linked to its agent backend session and the task's coordinator workflow. The runtime owns it independently of the desktop process.
- **Interaction request:** a question or proposed action from one worker instance that requires a response in a specific session.
- **Context update:** a user-initiated addition or correction to a running task. Each update has a stable ID, a revision within the task and an explicit list of recipients. Preserve the original brief and earlier revisions.
- **Event:** an ordered record of a runtime change, identified by a stable ID and associated with the relevant task, instance, session, or request.
- **History:** task metadata, outcomes, events, and permitted logs.

## 3. Functional requirements

### Guided workflow

#### Start from an idea

- [ ] Let users describe a goal before setup. Offer **Start a new project**, **Open an existing folder** and **Try a simulation**. For a new project, suggest a name and location, confirm before creating the folder and explain version history in everyday language. Allow planning without Git. Explain any missing safeguards before enabling writes.
- [ ] Recommend the starter coordinator, a suitable [agent and model](#agent-selection) and the [smallest team](#project-worker-selection). Explain why each is needed. Guide users through missing CLI setup and sign-in only when relevant. Preserve the draft through setup. Never clone, install, submit a prompt or switch to simulation without the user's choice.
- [x] Keep **Ask**, **Plan** and **Task** as the three modes. Explain whether the next action answers a question, proposes steps or can change files. Suggest a mode from the goal and let the user change it. Show **Simulation**, **Local preview** or **Live** for the selected action through review and results. Explain what will actually run and what it can change.
- [ ] Use the [Product Owner interview](#project-memory-and-product-owner-interview) to ask only questions that change the outcome. For “Build a checkout app for my shop,” ask which devices staff use, whether sales must work offline and whether receipts are needed. Let the user supply examples or screenshots. Turn answers into editable goals, exclusions and checks.
- [ ] Recommend technical choices such as architecture, dependencies, test strategy and work order. Explain trade-offs in cost, privacy and behavior. Keep the user in control of scope, design, spending and external actions. **Advanced** exposes coordinator, agent, model, worker, dependency, permission and verification details without losing manual overrides or changing the autonomy level.

#### Understand and control the work

- [x] Before starting, summarize the expected result, affected files, data sent to each provider, [usage estimate and budget](#token-efficiency), remaining decisions and how to stop. Flag unknown costs. Explain that closing the window can leave workers running and consuming quota. Keep **Pause** and **Stop** reachable when supported.
- [x] Show progress by user-visible outcomes, with completed checks, current work, waiting reasons and the next decision. Distinguish activity from verified completion. Link to the same worker sessions, timeline and network graph for technical detail.
- [x] For each approval, explain the purpose, target, expected effects, reversibility and consequence of declining. Disclose deletions, network access and private data exposure where applicable. Expose the exact action for inspection. Never infer safety or consent from missing information.
- [x] Group actions by intent. **Add information** uses Add Context. **Change direction** explains Steer or Replan. **Stop** distinguishes pausing, cancelling and an emergency kill, including what may continue. **Fix a problem** explains the cause when known, preserved work and eligible recovery actions such as retry, correction or agent handoff. Show the affected workers and any repeated work before confirmation.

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
- [x] Load rules, specifications, role definitions, and workflow instructions.
- [ ] Let users create, edit, extend, and remove agent profiles and worker roles independently. The starter workflow below is configurable. No role or agent name is required.
- [x] Preview affected assignments before removal. Require reassignment or report missing references before launch. Keep running sessions on their resolved configuration and refresh the graph for subsequent assignments.
- [x] Validate configuration and report errors clearly.
- [x] Version the configuration schema. Validate before applying changes, preserve the last usable configuration on failure, and report unsupported versions with migration guidance.

### Starter coordinator

The app already supports [worker specializations](#worker-specializations). The local starter checkout has 12 original roles and 24 additional roles. The requirements below extend that checkout and the Mandoor loader. Keep existing projects and custom coordinators usable without any of the new definitions.

#### Starter worker specializations

- [x] In `mandoor-coordinator`, add Markdown roles and declare their parents in `coordinator.yaml`. Start with **Developer → Mobile Developer → Flutter Developer** and **Developer → Backend Developer → Go Developer** and **Developer → Game Developer → Godot Developer**. Give each specialist a scope, required inputs, deliverables, checks and conditions for asking for help.
- [ ] Cover the remaining [Developer paths](#worker-specializations) in subsequent batches.
- [x] Specialize Reviewer by technology, Tester by platform and test type, Architect by domain and DevOps by infrastructure. Start with Flutter and Go reviewers, a mobile tester and an API contract tester. Add Migration Specialist under Developer for migration planning, execution and recovery. Keep independent review in a separate non-author session.
- [x] Add the following roles to the starter catalog.
- [ ] Offer each only when its responsibility applies. An Integration Engineer specializes Developer and follows the existing integration and authorship rules.

| Role | Responsibility |
| --- | --- |
| Researcher | Compare alternatives, cite sources and state uncertainties. |
| Business Analyst | Map business rules, exceptions and acceptance examples. |
| Database Engineer | Review schemas, queries and data migrations. |
| API Designer | Agree on request, response, error and compatibility contracts. |
| Accessibility Reviewer | Check keyboard navigation, screen readers and contrast. |
| Localization Specialist | Check message keys, arguments, plurals and layout using the en-US catalog. |
| Dependency Manager | Check versions, compatibility and upgrade impact. |
| Site Reliability Engineer | Define reliability checks, observability and recovery procedures. |
| Data Engineer | Specify data transformations, validation and failure handling. |
| Integration Engineer | Resolve conflicts and verify the combined revision. |
| Documentation Reviewer | Check instructions and examples against the implementation. |

#### Skill library

- [x] Give each skill a stable ID, applicability criteria, instructions and expected evidence. Let several roles reference the same skill. Resolve each selected skill once per worker and show its source. A skill grants no tools or permissions.
- [x] For Flutter, offer Dart, state management (Riverpod, BLoC or Provider), Clean Architecture, widget testing, performance optimization and internationalization. Select the relevant subset for the assignment. A Riverpod screen should receive Riverpod guidance without loading BLoC and Provider too.

#### Workflow presets

- [x] Recommend a preset from the brief and project context. Explain the match and let the user choose another preset or plan manually. Expand it into ordinary editable work items in [Prepare](#prepare-before-execution). Keep independent work parallel and flag a missing owner before launch.
- [ ] Reduce a proposed team to the smallest set that covers required checks when the brief narrows the scope.
- [ ] Treat these roles as starting suggestions. Apply the [standard SDLC](#standard-sdlc-workflow) checks for the actual scope. Opening a preset never starts work or approves a release.

| Preset | Suggested roles | Evidence to request |
| --- | --- | --- |
| Bug Fix | Developer, Reviewer, Tester | Reproduction and passing regression test |
| New Feature | Product Analyst, Architect, Developer, Tester, Reviewer | Acceptance examples and combined checks |
| New Project | Product Analyst, Architect, UI/UX Designer, Developer, DevOps | Reproducible setup and smoke test |
| Refactoring | Architect, Developer, Reviewer, Tester | Preserved behavior before and after |
| Performance | Performance Engineer, Developer, Tester | Comparable measurements on the same workload |
| UI Redesign | UI/UX Designer, Developer, Accessibility Reviewer | Interaction states and accessibility results |
| Release | Tester, DevOps, Technical Writer, Release Manager | Verified artifacts, release notes and rollback steps |
| Research | Researcher, Architect, Product Analyst | Sourced trade-offs and open questions |
| Code Audit | Reviewer, Architect, Tester | Findings linked to files and reproducible evidence |
| Migration | Architect, Migration Specialist, Developer, Tester | Data validation and a tested recovery path |

#### Project intelligence and context management

- [ ] On registration or refresh, inspect relevant local manifests and configuration per module. Identify languages, frameworks, dependency versions, architecture, state management, databases and ORMs, tests, design system, CI/CD, coding conventions and target platforms. Cite file evidence, distinguish declared from inferred values and let users correct them. Keep unknowns explicit. Respect project exclusions, skip secrets and never run project scripts during discovery.
- [x] Check Flutter, Go, Rust and Node.js manifest contents before recommending their declared roles. For example, confirm the Flutter SDK dependency in `pubspec.yaml` so a Dart-only package does not select Flutter. Respect disabled roles, explicit assignments and project settings.
- [ ] Assemble each worker's context from shared rules, project knowledge, inherited role instructions, selected skills, task instructions, verified dependency results and [live updates](#live-task-steering). Preserve the configured precedence and show the source of each part.
- [x] Choose among detected Flutter, Go, Rust and Node.js modules for one draft and validate selected manifests again before launch.
- [x] Show the resolved context size for each worker and enforce 1 MiB including memory and result instructions. Read each referenced project file once per resolution.
- [x] Trace each item's context to its sources during review. Count repeated files once, show memory freshness and identify unchanged workflow skills.
- [ ] Complete the context review. Flag additional stale sources and surface conflicting instructions before execution. If required context cannot fit, identify the excess and ask what to trim. Preserve mandatory rules and the original checkpoint.

##### Check project

- [x] Offer **Check project** after registration and from project settings. Use the local discovery above to summarize modules, suggested roles, available checks and anything Mandoor could not inspect. Allow **Skip**. Checking a project never starts a worker, contacts a provider or changes defaults.
- [x] Let users open a suggestion to see the module, supporting file and working directory. For a Flutter app and Go API, show where each test command would run. Offer **Copy command** for an unambiguous suggestion. Let the user choose between matching modules. Copying a command never runs it or counts as verification.
- [x] Explain conflicting evidence when several manifests indicate different checks for a single module.
- [x] **Check again** highlights changes since the last complete check of the same root and scope in the current window. Distinguish missing evidence from unreadable or excluded folders. A partial check cannot replace the baseline or silently remove a role. Preserve explicit choices and offer **Review suggestions** before saving changes.

### Prepare before execution

**Proposal.** Use **Prepare** for the Scope and Design stages of the [starter workflow](#standard-sdlc-workflow). The later Preparation stage covers release artifacts. Keep **Ask** direct. **Plan** can explore open questions and stops at a proposal. A user can also go straight to **Task** with a clear brief and a single assignment.

The coordinator supplies rules and roles. During **Plan**, the planning agent uses the permitted context to propose the smallest set of assignments that covers the brief. It explains which items can run together and which decisions still need the user. The runtime validates the proposal and controls execution. Preparing a draft locally never sends a prompt, creates a worktree or starts a worker.

#### What must be ready

| Part of the draft | What the user can review and edit |
| --- | --- |
| Brief | Desired behavior, exclusions, constraints and testable acceptance criteria. Distinguish confirmed decisions from assumptions and open questions. |
| Context | Relevant project notes, references and the base revision when applicable. Show the source and freshness of each input and who will receive it. |
| Assignments | For each item, name its owner, required inputs, write scope, expected output and dependencies. Agree on shared interfaces before splitting work across agents. |
| Verification | Link each required criterion to an owning item, a check, the expected result and an independent verifier where required. |

- [ ] Build one editable draft from the brief, [Project Memory and interview](#project-memory-and-product-owner-interview) and any proposed work items. Let the user mark which open decisions affect scope or acceptance and defer incidental questions.
- [x] In **Task**, show **Need Input** for an unresolved decision marked as required and **Blocked** for an invalid assignment, missing check or failed prerequisite. Identify the exact question or item to fix. Show **Ready to start** when the draft is complete and [preflight](#preflight-and-execution) allows launch. Busy workers only delay scheduling.
- [x] Bind **Start task** to the reviewed draft and revalidate it at launch. A changed criterion, input, assignment or base revision invalidates that review. A preview-only adapter stays preview-only. Keep project details private and apply the existing approval rules to every action.

#### Resolve decisions and check coverage

- [x] Ask once when the same explicit field in the brief and a recalled decision or constraint has conflicting values. Show sources and recipients.
- [x] Include explicit fields and opposite rules from single assignments. Show which instructions each option changes and let the user keep an exception for the named workers. Warn when an instruction still contradicts the answer.
- [ ] When a decision could change scope, compatibility or acceptance, show the conflicting sources, the affected items and what each option changes. Ask once for all consumers of the same decision. Label recommendations as proposals. A clear brief can proceed directly to review.
- [ ] Link each required outcome to its owner, expected result and check. Use concrete examples for ambiguous behavior, failure cases and explicit exclusions. Flag missing coverage, contradictory expectations and proposed work outside the brief. Ask the user to resolve a scope change. Never silently drop a required check to make a plan fit.
- [x] Identify recipients of a named output in YAML and the Task editor. Block launch when the owner, check or dependency is missing.
- [x] Distinguish a missing prerequisite from an input the plan will produce. A planned file needs an earlier item that may write it. Without one, the launch is blocked and the item is named. Warn when nobody checks the producer. Its consumer starts only after the combined result contains the file.
- [x] Accept planned inputs in workflow YAML and in proposed plans.

For example, if the brief says “all matching orders” and an older note says “current page,” ask which behavior applies to this task. For all matches, a two-page example should catch a first-page-only export. An archived order tests the exclusion. Show the API, Flutter and test assignments affected by the answer. Save a project-wide decision only on request.

#### Rehearse the plan

- [x] Rehearse an edited or manual Task with current capacity, one slot or one unavailable item. Show groups, dependencies and missing independent checks. Discard the trial without changing the draft.
- [x] Extend **Simulate workflow** to named resource constraints in the current edited draft, including manual plans. Reuse the scheduler's eligibility rules with a snapshot of capacity. Show what can start, which dependency or resource holds each remaining item and whether the plan can reach independent verification.
- [x] Let users try fewer slots, an unavailable verifier or a failed prerequisite. Explain what can still finish and offer the smallest fix, such as reassigning a check to an eligible non-author. Keep experiments separate until the user applies a change and reviews it. Never reserve capacity, run checks, call a provider or mark results verified during rehearsal.
- [x] Offer an optional limit on worker attempts for the whole mock task. Count each dispatched attempt once, including retries, corrections and replacement sessions. Queued items and reconnects cost no attempts. Warn if the remaining allowance cannot cover required checks. Reserve an attempt atomically at dispatch and persist the count across restarts. At the limit, let active work finish and require user approval to raise the limit before starting more. Keep this separate from provider usage and cost reporting.
- [x] Verify the remaining attempt allowance in the checkpoint handoff flow and warn when a reviewed plan edit exceeds that allowance.

#### Save and resume a draft

- [x] Offer **Save draft** for unfinished plans, including open decisions and manual assignments. Keep versions private to the project and flavor. Reopen the exact saved version, flag changed inputs and require a fresh review. Never restore approval grants or launch tokens.
- [x] Record the accepted draft revision and task ID together. If the launch reply is lost, reconcile with the runtime and open the existing task. A second click or restart must never dispatch the same launch twice. **Run again** creates a separate draft for review.

#### Review changes before starting

- [x] Keep a summary visible in **Review task**. Count distinct assignments, occupied and available slots, write scopes, required checks and blockers. Show which workers can start together and why others wait. A search or collapsed group never removes work from the plan. Show how many assignments are hidden and offer **Show all**. An empty Task draft cannot start.
- [x] Drop late review reports after the active draft or project changes. Keep earlier questions, notes and checks out of the new editor.
- [x] Focus a required answer or missing result check. Open project settings for a failed folder or Git check. On return, keep the brief, selections and scroll position.
- [x] Link worker and provider blockers to assignment controls or provider settings. Preserve the draft on return and recheck without dispatch.
- [x] **Check again** shows what changed since the previous successful review, including recipients of context, permissions and checks. Preserve manual choices and require a fresh review of changed inputs. Rechecking never starts work.

#### How the runtime coordinates the work

- [x] After **Start task** and each verified result, use the [existing scheduler](#plan-and-schedule) to dispatch eligible items within capacity. Give each worker its part of the brief, approved references, relevant criteria and the verified outputs it depends on. Record which attempt supplied each input.
- [ ] If a worker identifies a missing dependency, hold the affected work and let unrelated items continue. Show the proposed change and its effect on assignments, checks and permissions. Require a fresh review before applying it and reject dependency cycles.
- [x] When verification fails, show the failed criterion, expected and observed results, revision and responsible item. Offer **Return for correction** to start a linked attempt after review. Hold affected dependents, preserve unrelated results and ask for an owner if the evidence is ambiguous. Never retry a rejection automatically.
- [x] After a correction, rerun dependent work whose inputs changed and repeat required checks on the new combined revision. Report each criterion with its result and supporting evidence. A worker's completion message alone cannot satisfy a check. Keep release approval separate.

#### Track shared inputs through execution

- [x] Block approval on earlier Git findings after a later mock edit and offer a new read-only check on the latest candidate.
- [x] Before a mock release decision, preview a replacement result and repeat the affected non-editing attempts. Verify that earlier findings cannot pass on the same commit after restart.
- [x] In mock Tasks, give a shared output such as an API contract a stable ID, a producer, a version and an acceptance check. Record the exact version and producing attempt each consumer used. Distinguish a scheduling dependency from a consumed input. The producer attempt serves as the version. Only a passing finding can unblock a recipient.
- [x] Replace a checked non-editing result during a mock task. Show direct recipients and downstream work, wait for the new check, preserve unrelated findings and refuse to interrupt active recipients.
- [x] Before accepting a checked non-editing result replacement through **Replan** in a mock task, list the direct and indirect consumers, affected checks and decisions that would expire. After acceptance, hold affected queued work, prevent stale attempts from merging and mark earlier evidence as superseded. Preserve unrelated results. Require a reviewed correction for work already started. Retain unmerged edits waiting for consent or blocked from merging. An active recipient must finish or stop and a merged edit requires a new task.
- [x] Recheck input versions at dispatch, integration and verification, including after restart. A late result against an old contract cannot clear the hold even if the Git commit is unchanged. Repeat required checks on the current combined revision before release.

### Review task results

**Proposal.** Use the criteria agreed in [Prepare](#prepare-before-execution) to answer three questions when work stops. What changed? What was verified? What still needs a decision?

- [x] Offer a reviewable session summary with decisions, evidence, blockers and unfinished steps. Derive the summary from the recorded attempts, checks and revisions. Show execution status separately from verification. A finished worker can still have an unchecked result. Identify owner reports, simulated checks, rejected results and passes on older revisions. If no checks were defined, say so.
- [x] For each required check, show the expected and observed outcome, verifier, attempt and revision. Highlight missing or stale evidence first. Only current evidence meeting the agreed verification requirements counts. A required independent check still needs a non-author. Keep release approval separate.
- [x] For Git tasks, show the recorded base and combined commits, changed files grouped by work item and a read-only diff between those commits. Identify integration edits separately when attribution is uncertain. If a commit is unavailable, explain the gap. Never substitute the user's current checkout.

#### Try and revise the result

- [x] In **Results**, lead with the outcome, how to try it and what remains unverified. Identify the exact revision or artifact and where it lives. Explain whether the original project has changed. Only offer actions supported by the environment. If a preview is unavailable, show the missing prerequisite and a concrete next step.

| Project | Useful first preview |
| --- | --- |
| Web, desktop or mobile app | Open a local page, launch the build or select an available simulator or device. |
| Backend or automation | Inspect a sample request and response or a dry run using sample data. |
| Godot game | Play the selected build or scene. |
| CSV cleanup or data analysis | Compare sample rows, counts and exclusions, then open the output file, chart or report. |

- [ ] Opening Results never executes code. Review commands and access before launching a preview. Show how to stop it. Label simulated examples explicitly and keep them separate from verified outputs.
- [ ] Let users select an element where supported or annotate a screenshot, then describe the desired change. Attach the selection to the exact preview revision in an editable follow-up. Show the proposed scope, what to preserve and the before/after comparison. Reconfirm the target when the preview changes.
- [x] Explain how to keep or share the result. Distinguish a local preview, applying changes to the project, packaging and publishing. Show the destination, prerequisites and rollback options. Preserve the user's control of merges and require separate explicit approval for publication.

#### Return to an earlier version

- [ ] Show named versions linked to tasks, decisions, checks and available artifacts. When a user returns, show the last verified version, unfinished work and the next step. Offer **Preview**, **Compare** and **Restore** where supported.
- [ ] Preview the changes before restoring. Preserve current edits and create a new recoverable revision after confirmation. For a partial request such as “Restore the previous layout but keep login,” propose a scoped task with checks for both behaviors. Keep the original history intact.
- [ ] Separate source recovery from databases, user data and external actions. State what cannot be undone. Block unsupported restores, including projects without a usable snapshot. Never imply that killing a worker reverses a completed action.

#### Investigate failed checks

- [x] Offer **Compare with base** for a failed repeatable check. Reuse matching evidence or let the user review a bounded rerun of that check on the recorded base in an isolated worktree. Apply existing permissions. Opening the result never executes a command.
- [x] Compare the check definition, inputs, environment and observed failure. Report **Failed only on candidate**, **Same failure on both** or **Inconclusive**. A missing test on the base, a different failure or inconsistent runs are inconclusive. A matching failure helps triage but never waives a required check.
- [x] At [autonomy level 4](#autonomy-levels), pause automatic corrections after two consecutive identical self-check failures on the same work item, revision and inputs. Show both attempts in **Need Input**. Keep unrelated work running. A restart or agent switch preserves the hold and remaining attempt budget.
- [x] Let the user review a change to the failing item's instructions or inputs through **Steer** or **Replan** before resuming within budget. Offer cancellation if the work is no longer needed. Reviewer rejections always use **Return for correction**.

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

#### Project follow-ups

**Proposal.** Preserve useful discoveries without expanding the active task. The coordinator defines who investigates or files an issue. Mandoor keeps the local record and links it to later work.

- [ ] Let any worker record a non-sensitive, out-of-scope bug, optimization or technical debt item as it is discovered. Save a short observation, impact, evidence reference, affected repository or module, source task, attempt and revision when available. Keep the record private to the project and flavor, independent of history export. Route security concerns only to the private coordinator session.
- [ ] Return task regressions to their owner. Apply the [Tester and Maintainer rules](#standard-sdlc-workflow) to unrelated findings. Group confirmed duplicates while retaining each source. Search open and closed issues in the affected repository before filing. Verify the destination and remove private details before any authorized post.
- [ ] Keep suggestions local when access or authorization is missing. Show the reason. If submission loses its receipt, check the tracker before retrying. Leave an uncertain result pending for review.
- [x] Let the user save a bug, optimization or technical debt item from a worker attempt, with its impact, affected part, check, task, attempt and commit. Keep it private to the project and flavor.
- [x] Add another attempt to an item that describes the same thing, and keep every source.
- [x] In **Projects → Follow-ups**, show open items with links to the originating evidence and any confirmed issue. Offer **Draft task** with an editable brief and proposed check. Reopen an existing linked draft on repeated clicks. Starting work requires the usual review. Keep the original task and its verdict unchanged.

### Projects
- [x] List, add, edit, and remove registered projects without deleting their source files.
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
- [x] Store shared project context once. Each worker may add role-specific instructions, project-relative reference files, a default agent profile and model, and a capability policy. Show the source of each inherited value.
- [ ] Distinguish what the agent supports from what the project allows. Show supported, unavailable, and restricted capabilities. Intersect project restrictions, worker restrictions, adapter support, and mandatory policy. An override can narrow permissions but cannot grant an unsupported or prohibited action.
- [x] Resolve references inside the registered project and report missing or unreadable files before execution. Pass only the selected project's context and the assigned worker's instructions to that instance. Keep sensitive context out of shared history.
- [x] Resolve settings again when a task starts. Snapshot the effective role, agent, model, context, and capability policy for each instance. Later edits apply to future runs. Preserve mandatory runtime restrictions.

#### Project worker selection

- [x] Start new projects with an empty selection. Keep the full coordinator catalog searchable. Suggest a small set of roles from the stated project purpose, [local project checks](#check-project) and the brief. Explain each suggestion and let the user apply, change or skip it. Registration needs no provider call.
- [x] Distinguish **Enabled** (available in this project), **Default** (prefilled in a new draft) and **Assigned** (included in this task). Defaults must be enabled. Only reviewed assignments can run, consume slots or receive context. If a required role is missing, explain the gap and offer to review the selection. Never enable it silently.
- [x] Preserve existing projects, explicit choices and active sessions. Newly discovered roles stay off until selected. A coordinator refresh or a new workflow suggestion must never restore a disabled role.

For a project limited to cleaning CSV files, suggest **Data Engineer** for a read-only inspection or plan. For a transformation, identify who can write the output and who verifies row counts, duplicates and missing values. Add an independent verifier when required. Keep unrelated mobile, web and release roles off. Apply the usual code checks if the task also changes a cleaning script.

#### Worker specializations

- [x] Let the coordinator define reusable role hierarchies and let users extend them privately per project. Any role can have specializations, including Tester, Reviewer and DevOps. Keep existing standalone roles usable and allow selection at any level.
- [x] Link each child to one parent by scope and stable ID. Apply role instructions once from the root to the selected role, then apply project context, project worker settings and task instructions. Preserve all parent restrictions. Keep **Duplicate** as an independent copy.
- [x] Reject cycles and missing parents before launch. Show affected descendants and assignments before removal. Apply parent edits to future runs and keep the resolved instructions for active sessions and agent handoffs.

Example Developer paths are configurable. A project can use **Developer** alone or enable only the specializations it needs.

| Parent under Developer | Example specializations |
| --- | --- |
| Web Developer | React, Vue, Svelte |
| Backend Developer | Rust, Go, PHP, Python, Node.js |
| Mobile Developer | Flutter, React Native, Swift, Kotlin |
| Desktop Developer | Rust GPUI, Tauri, Electron |
| Game Developer | Godot, Unity, Unreal Engine, custom engines |
| Database Developer | PostgreSQL, SQLite |
| Embedded Developer | Embedded Rust, C |

For **Developer → Mobile Developer → Flutter Developer**, Developer supplies the shared engineering rules, unit tests, commits and checkpoints. Mobile Developer adds lifecycle and permission checks. Flutter Developer adds Dart conventions and widget tests. The project supplies its architecture and design system.

##### Game development

Start with **Developer → Game Developer → Godot Developer**. Game Developer adds gameplay, game loop, physics, rendering, animation and frame rate checks. Godot Developer adds scenes, nodes, signals, resources and the project's GDScript or C# conventions. The project supplies the genre, architecture and target platforms.

- [x] When the relevant module contains `project.godot`, suggest Godot Developer if enabled. Show the manifest path as evidence. Keep the suggestion scoped to that module, even when the same repository contains a backend.
- [x] In project settings, offer a searchable **Target platforms** multi-select combobox. Examples include Windows, Linux, macOS, Android, iOS and Web. Keep targets separate from the engine hierarchy. Show them in the assignment preview so one Godot Developer can plan checks for several targets.

Optional supporting roles can evolve with project needs. Select only those relevant to the brief.

| Role | Focus |
| --- | --- |
| Game Designer | Mechanics, progression and balance |
| Game Tester | Playtesting, progression blockers and edge cases |
| Technical Artist | Shaders, materials and asset optimization |
| Level Designer | Level layout and environments |
| Audio Designer | Music and sound effects |

#### Worker hierarchy

- [ ] Use the same role tree in **Management → Workers** and **Project settings → Workers & Capabilities**. Let users browse the read-only coordinator catalog or select a project to see its inherited, customized and local roles together. Identify each role by scope and stable ID, even when names match.
- [x] Let users add a specialization under the selected role, change a local role's parent or make it a standalone role. Preview the old and new paths, affected descendants, defaults and assignments, and changes to inherited instructions and restrictions. Validate the whole branch against the existing single-parent, cycle and eight-level rules before saving.
- [x] Keep role settings separate from inheritance. Disabling a parent leaves enabled children selectable. Children still inherit instructions and restrictions. Each role keeps its own enabled state, agent and model choices.

##### Enhance with prompt

- [ ] Select a role and describe the desired change in plain language. **Improve this role** edits the local instructions or creates a project override for an inherited role. **Create specialization** drafts a new child. Allow a prompt to propose a new parent for a local role. Ask the user to resolve an ambiguous target or parent by its full path.
- [ ] Show the chosen provider, model and exact text to be sent, including the selected instructions and relevant parent rules. Exclude unrelated roles, project files, credentials and task history. Require explicit approval before sending to a provider. Keep manual editing available offline.
- [ ] Return an editable draft. Highlight additions and removals, explain each change and preview the effective instructions for affected roles. Keep inherited rules in their source. Suggestions may refine responsibilities, inputs, deliverables and checks. They cannot grant permissions, change accounts or run a task.
- [ ] Let the user refine the draft with another prompt, edit it directly or discard it. Before **Save project**, revalidate the hierarchy and require another review if source settings changed. Save only the reviewed changes in the selected project. Preserve active sessions and handoffs. Use [Live Task Steering](#live-task-steering) for a running assignment.

For example, select **Flutter Developer** and ask “Use Riverpod for new screens and require widget tests for loading, error and empty states.” Show the proposed project instructions beside the inherited Mobile Developer rules. To keep Flutter Developer general, choose **Create specialization** and preview **Flutter Developer → Riverpod Developer** instead.

##### Worker revision history

- [x] For each manual save, show a private revision of the project's role settings with its journal ID, time and changed fields. The user is the only author so far.
- [ ] For each prompt-assisted save, keep a private revision of the project's role instructions and parent choice. Identify the project, role and revision by stable IDs. Show the time, author and changed fields. Keep the prompt conversation, credentials and file contents out of revision history.
- [x] **Compare with editor** resolves both versions locally for the same sample assignment. It shows changed lines and names the broader roles this project changed since.
- [x] Show the inherited rules next to both versions, and flag changes in the shared coordinator since the earlier save. Use the local resolver without contacting a provider or starting a worker.
- [x] **Restore as draft** opens an earlier revision in the [worker editor](#workers). Show the difference from today's settings and the affected descendants. Revalidate the parent and current restrictions. Saving creates a new revision. Cancel leaves the current role intact. Keep earlier runs, the shared coordinator and other projects unchanged.

#### Project Memory and Product Owner interview

- [x] Keep confirmed decisions, their rationale, constraints, verified outcomes and open questions locally, scoped to the stable project ID and app flavor. Link each entry to its source task, date and relevant files. Save only what the user writes, never raw chat transcripts.
- [x] Link an entry to the combined commit of its task, and offer a draft from the recorded results when a task ends. Save it only after the user confirms it.
- [x] Before **Ask**, **Plan** or **Task**, retrieve only entries relevant to the current prompt and project. Check the referenced files for changes and flag stale entries.
- [x] Flag conflicting named fields and explicitly opposite requirements in the brief and recalled decisions or constraints, including conflicts between notes.
- [ ] Detect broader contradictions and expand the search only when needed to answer the question or verify the work.
- [x] Before **Plan** or **Task**, ask the Product Owner only about gaps marked in the brief and related open questions in Project Memory. Skip the interview for a clear brief. Show the resulting brief for review before execution.
- [ ] Have the coordinator or Product Analyst compare the meaning of the brief with the retrieved context, and ask about unmarked gaps that affect the goal, scope, constraints or acceptance criteria. This needs a real agent.
- [ ] Update the summary after a decision is confirmed or a task is verified. A newer confirmed decision supersedes the old one. Treat recalled content as context only. It cannot approve actions, expand permissions or replace a checkpoint for work in progress.
- [x] Keep memory separate from the coordinator checkout and optional task history exports. Show what each agent will receive in the review. Switching projects clears the recalled context and invalidates the previous review.

#### Project privacy and coordinator access

- Treat every project registration as private by default, regardless of Git visibility. Registration works without selecting a coordinator. At task launch, the runtime reads the selected coordinator's rules and roles and combines them with project settings locally.
- Keep the project registry, project-to-worker assignments, and overrides in the flavor's local state. Dashboard connections are computed locally. A second user selecting the same coordinator must see only their own registered projects.
- Treat the coordinator checkout as read-only during project registration, editing, execution, and removal. Never write, stage, commit, or push project names, IDs, paths, remote URLs, submodule details, source, context, task descriptions, sessions, logs, or history to it. This includes ignored and untracked files.
- [x] Apply the same isolation when fetching or updating a Git-backed coordinator. Coordinator instructions cannot authorize publishing project data.

### Agents and workers
- [x] Support multiple agents and multiple worker instances per agent.
- [x] Support multiple instances of the same worker role where needed.
- [x] Allow per-worker agent and model selection.
- [ ] Build one [agent selector](#agent-selection) from supported local installations and profiles registered in Mandoor. Resolve each profile to its adapter and local setup. Keep the stable ID for configuration and show the display name in forms.
- [x] Let users choose a model from a searchable combobox with model icons in project defaults, worker settings and **New Task**.
- [x] Register multiple Codex CLI profiles by label and home. Verify sign-in on demand. Choose the profile per project, worker or assignment in **New Task**.
- [ ] Verify separate real logins, add other providers and show remaining quota where a provider reports it.
- [x] When a Codex CLI account reports exhausted credit or quota, keep the blocked work visible and offer a switch to another signed-in account. Let queued work use the new account after a fresh review. Never replay a started run automatically.
- [x] Keep each Codex account's credentials in the provider's own sign-in storage. Store only a local label and profile reference. Never write account labels, home paths or credentials to the coordinator, history or logs.
- [x] Have each adapter declare its capabilities for streaming, structured events, interactive input, approvals, cancellation, resume, model discovery, and usage reporting. Disable unsupported controls and explain limitations.
- [x] Show worker status and execution output.

### Dashboard and project connections
- [x] Open the Dashboard in **Overview**. Summarize worker activity by project and offer **Network** for inspecting connections.
- [x] Show a live network graph from coordinator to workers to projects. Use stable IDs so shared roles appear once and unrelated roles with identical names stay distinct.
- [x] Derive coordinator-to-worker links from role definitions. Derive worker-to-project links from enabled project roles and current assignments. Show a project-only role under its project scope without inventing a shared definition. Identify inherited overrides on the affected project link.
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
- [x] Track task and worker progress, results, and failures.
- [x] Support explicit cancellation; do not equate closing the UI with cancellation.

### Autonomy levels

- [x] Let a project set an autonomy limit and a task choose a level within it. Show the effective level, actions that can proceed and decisions that still need the user. Preserve existing behavior when unset. A level can narrow the selected mode, adapter capabilities and permissions. It cannot expand them.

| Level | Allowed behavior within the reviewed scope |
| --- | --- |
| 0 — Observe | Read permitted context and report observations. |
| 1 — Propose | Recommend a plan or changes and stop before execution. |
| 2 — Assisted | Ask before executing each proposed work item. |
| 3 — Supervised | Schedule approved items and pause at required decisions or unexpected changes. |
| 4 — Autonomous | Coordinate execution, verification and bounded corrections within the approved plan. Escalate when a limit is reached or the plan must change. |

- [x] Keep **Ask** and **Plan** read-only. Preserve explicit start, independent review and all required approvals, including destructive operations, sensitive external actions and publication. At level 4, limit automatic corrections to self-check failures within a reviewed attempt budget. A reviewer rejection still requires **Return for correction**. Stop on uncertain side effects.

### Preflight and execution
- [x] Before launch, check project access, coordinator configuration, agent availability, authentication, model, required capabilities, and workspace conflicts. Report each check as passed, failed, or unverified with a reason. Block missing prerequisites and unresolved write conflicts.
- [x] Enforce project and global capacity before starting workers. Isolate or serialize writes to the same workspace. Continue scheduling eligible work from other projects when a project is full.
- [x] Track worker state separately from task outcome and session connectivity. Validate each transition against the lifecycle below.
- [x] Distinguish completed, failed, cancelled, and interrupted workers. Mark a task successful only after all required workers and checks succeed.
- [x] On cancellation, stop queued work, invalidate open requests, ask the backend to stop, and verify termination of owned processes and descendants. Report any unconfirmed stop and retain the workspace lock until safe.

| Worker state | Next step |
| --- | --- |
| Queued | Enter Starting when capacity and workspace access are available. |
| Starting | Enter Running when the backend confirms startup. |
| Running | Continue, wait for a request, back off, or finish. |
| Waiting Input / Waiting Approval | Return to Running when the backend resumes. Keep other outstanding requests visible. |
| Rate Limited / Retrying | Wait for the allowed retry time, then retry only if safe and within budget. |
| Interrupted | Reconcile with the backend before resuming. Otherwise keep the interruption visible. |
| Completed / Failed / Cancelled / Killed | End the attempt and invalidate its remaining requests. |

Any nonterminal attempt can fail, lose its session, or receive a cancellation or kill request. Mark it Cancelled or Killed only after confirming that execution stopped. A killed attempt is final and appears under the **Canceled** filter with its own label.

#### Kill a task or worker

Use **Kill** when an agent ignores its instructions, invents facts or changes the wrong things. **Cancel** ends work that is no longer needed. **Kill** also covers workers that Cancel cannot stop today, and treats their unfinished output as untrusted.

- [x] Offer **Kill task** for all workers of a task and **Kill worker** for one instance. Allow it in every state that has not ended, including waiting for input or approval, rate limited, stopping and interrupted.
- [x] Save the kill before acting on it. From that moment, start no queued worker of the task, run no new merge or check, return an unfinished merge to the last good revision, close its open requests without approving them and reject late output or results. After a runtime restart, continue the kill and never resume the work.
- [ ] End the worker's process and all its descendants immediately. Do not wait for the agent to agree or finish its step. Ask the provider to stop any work that runs outside those processes.
- [x] Show **Killed** only after confirming that everything stopped. Otherwise show **Kill not confirmed**, name what may still be running, keep the slot and workspace lock, and offer **Try again**. Never report an unconfirmed stop as successful.
- [x] Keep the killed worker's files and commits in its own worktree for inspection. Never merge them, pass them to another worker or save them to Project Memory. Delete them only when the user chooses **Discard changes**.
- [x] Killing one worker holds only the items that depend on it. Killing a task leaves other tasks running. Work already merged stays on the task's combined branch, and its release decision closes.
- [x] List approved actions that already ran, such as a command or a publication, and say that Kill cannot undo them.
- [ ] In a project without Git, list the changed files that Mandoor can identify and never revert them automatically. No adapter edits such projects yet.
- [x] Offer **Restart with corrections** for mock tasks. Start a new linked attempt in a fresh session from the last good revision, with the original brief and the user's correction. Leave out the killed conversation and its approvals, and require a new review before launch.
- [x] Warn **May be off track** when a running worker changes files outside its write scope. Show the evidence beside **Kill worker**. A warning never kills work by itself, and no warning does not mean the work is correct.
- [ ] Also warn when a running worker repeats the same failing step or reports a file or check that does not exist. This needs the tool events of a real adapter.

#### Project capacity

- The runtime reserves one project slot per worker instance atomically before Starting, across all tasks, roles, and agents. A task with three instances can consume three slots. Never count a role definition, a queued instance, or an idle default as occupied.
- Keep the slot while an instance is running, waiting for input or approval, backing off, or stopping. Release it once when execution has ended. Reconcile uncertain sessions after a restart before reusing their slots. A retained failure indicator consumes no slot.
- Queue excess instances with the blocking reason. Recheck eligibility when capacity changes. Increasing a limit can admit queued work immediately. Lowering it never terminates existing workers and blocks new starts until usage drops below the new limit.

### Parallel orchestration

#### Plan and schedule
- [x] Store a task as work items. Record each item's outcome, role, agent, model, write scope, checks and the items it waits for. Reject unknown items and cycles.
- [x] Start every ready item at once within the project and global limits. An item waits only for the items it names. Keep existing stages as a shortcut that adds the matching dependencies.
- [x] When an item fails or is cancelled, hold only the items that depend on it and continue the rest. Let the user retry the item, reassign it or cancel its dependents.
- [x] Let **Plan** propose work items for the user to edit and review. A proposal never starts work.
- [x] Have Mandoor inspect manifests locally within each work item's module or submodule. Use signals from `Cargo.toml`, `go.mod`, `pubspec.yaml` or `package.json` to help the coordinator suggest an enabled specialization. Show the evidence in the plan. Keep the project default when evidence is ambiguous and respect explicit assignments. Never enable a role automatically.
- [x] Show in the review how many workers can start together and why each remaining item waits. Point out overlapping write scopes and plans that run entirely in sequence.

#### Shared files and test resources

- [x] Identify shared write targets such as lockfiles, generated clients and migration registries across declared mock write scopes. Propose an explicit order. Show which independent work can proceed while that owner supplies the change.
- [x] Let mock items declare exclusive use of a test database, emulator or port. Prefer isolated resources where available. Otherwise reserve all declared resources and a worker slot together across tasks managed by the runtime. A waiting item holds neither. Show the blocker and release reservations only after confirming the owner stopped using them. Reconcile uncertain ownership after restart.

#### Agent communication

- [ ] Route structured messages through the runtime within one task. Record a message ID, type, sender and recipient instances and sessions, work item, time, delivery status and any relevant revision or evidence reference. Expose the exchange in the local timeline. Keep content out of shared configuration and history exports.

| Message | Purpose |
| --- | --- |
| `QUESTION` | Ask another worker for clarification. |
| `DECISION` | Communicate a decision with its source and scope. |
| `BLOCKER` | Explain what prevents an item from continuing. |
| `DEPENDENCY` | Request an input from its owner. |
| `CHANGE_REQUEST` | Propose a correction with evidence. |
| `CONTRACT` | Share a versioned interface agreement. |
| `HANDOFF` | Identify the result, checkpoint and next unfinished action. |
| `ESCALATION` | Ask the coordinator or user to resolve an outstanding decision. |

- [ ] Reuse delivery receipts and recovery rules from [Live Task Steering](#live-task-steering). Reject duplicate, stale and cross-project deliveries. Messages cannot approve actions, change ownership or alter dependencies by themselves. Route plan changes through **Replan** and transfers through [Switch agent](#dynamic-handoff-between-agents). Hold only affected work and restrict sensitive findings to the private coordinator session.

#### Dynamic handoff between agents

- [ ] Let the user request a handoff during a run or after an interruption. The coordinator can suggest a replacement. Keep the task and work item IDs, role, dependencies, mode, write scope and acceptance criteria. Let independent items continue.
- [ ] After each confirmed step, save a local checkpoint that any supported adapter can read. Include the goal, relevant instructions and references, decisions, completed steps, workspace revision, changed files, check results, blockers and next unfinished action. Distinguish verified results from agent claims.
- [x] Before transferring ownership, confirm the source has stopped writing and reconcile the checkpoint with the actual workspace, including uncommitted changes. If ownership or an action's outcome is uncertain, keep the item **Interrupted** for review. Never repeat an uncertain side effect.
- [x] Preview the context that will reach the destination and recheck its capabilities and permissions. Send only approved, project-scoped context. Keep credentials, raw provider sessions and private checkpoints out of the shared coordinator. Never transfer approval grants or broaden the original permissions.
- [x] Start a linked attempt and a fresh session on the destination after user confirmation. Resume at the next unfinished step. Preserve authorship and review independence. Record the source, destination, checkpoint, reason and outcome in the local timeline. Recover a handoff after restart with at most one active owner.

#### Isolate workspaces
- [x] In Git projects, create one worktree and one branch per writing worker from a recorded base commit. Use `worktrees/<task>/<worker>` in the flavor's local data and `mandoor/<task>/<worker>` branches. Start an item that waits for others from the combined revision containing their results. Never use the coordinator or the user's own checkout. Include the worktrees and branches in the launch review.
- [x] Warn before launch when the project has uncommitted changes, because worktrees contain only committed files. Let the user stop and commit first or continue from the recorded commit. Never commit, stash or copy those changes automatically.
- [ ] Allow one writer at a time in projects without Git or without a commit. Apply the same rule to projects with submodules until their worktrees pass testing, because Git advises against multiple checkouts of a superproject.
- [ ] Give each worker its own temporary folder.
- [x] Report missing untracked files such as dependencies or local settings. Never copy credentials automatically.
- [x] Compare each finished item's changed files with its write scope. Block integration of unexpected changes until the user reviews them.
- [x] Remove a worktree only when it is clean and its commits are integrated. Otherwise keep and list it with its size and the reason. Never force removal without explicit approval.

#### Combine and verify
- [x] Keep one checked merge active per task across restarts. Reuse the completed result, verify the revision and refuse a check of uncertain outcome.
- [x] Merge finished items into the task branch `mandoor/<task>/combined` one at a time in dependency order. Run the affected checks after each merge. Skip repository hooks in Git commands that Mandoor runs.
- [ ] On a conflict or a failed combined check, keep the last good revision and create an integration assignment for one Developer instance. Never choose a side automatically.
- [x] Bind parallel mock checks to the combined revision. Revalidate the checkout across restart and before accepting a result. Keep unverified results out of dependent work.
- [ ] Run review and tests in parallel against the combined revision. An author of any included item, including an integrator, cannot approve it.
- [x] Tie the release decision to the combined commit. Recheck the worktree before approval and record the commit with the decision. Leave pushing and merging into the project's own branches to the user.

#### Use native agent features
- [x] Declare per adapter whether it supports subagents, its own worktrees, session resume and session fork. Enable a feature only after its permissions, cancellation and token reporting are verified.
- [ ] Allow native subagents for searches, reading and self-checks inside one assignment. They keep the worker's permissions and workspace, and their checks never count as independent review. Show their activity and usage where the adapter reports them.
- [ ] Keep Mandoor in control of worktrees. Turn off an agent's own worktree creation so each workspace has one owner.

#### Recover and measure
- [x] Record each worktree, branch, base commit and merge before and after the operation. After a restart, compare the records with Git before continuing. Never repeat a merge with an unknown outcome or delete an unrecognized worktree.
- [x] Show elapsed time, total worker time, waiting time, conflicts and token counts per task so users can compare parallel and sequential runs.

#### Worker performance and cost

- [x] Show recorded work by role, agent, model and mode, for one project or all. Include the number of attempts, average working and waiting time, first checks passed, results verified at the end, failures, replaced attempts and reported tokens. Keep simulated and live work apart and link the latest attempts.
- [x] Compare similar tasks by role, agent, model and workflow. Show the sample size, elapsed and waiting time, first-pass checks, corrections, failures and verified outcomes. Link back to the attempts and distinguish mock from live runs.
- [x] Break down reported input, cached input and output tokens by attempt, including retries and handoffs. Name attempts without a report and say that the cost is unknown.
- [ ] Break down reported input and output tokens by attempt, including retries and handoffs. Show estimated cost only with a known rate, currency and pricing date. Mark incomplete usage or prices as unknown. Suggest trimming duplicate context or redundant steps and compare the effect on cost and quality without skipping required checks.

#### Token efficiency

**Proposal.** Reduce total tokens per verified result, including planning, corrections and handoffs. Keep required checks, independent review and project restrictions intact.

- [x] **Measure before sending.** In the existing review, estimate input tokens locally per worker and for the whole draft. Include the prompt, instructions, memory and references. Show the largest contributors and count shared text in every request that includes it. Use a model-specific counter when available. Otherwise show bytes and flag incomplete estimates. Keep the 1 MiB context limit separate.
- [x] **Avoid unnecessary calls.** Keep file discovery, routing by manifest, draft simulation, status updates and result summaries local. Use one responder for a simple Ask. For Task, suggest the smallest team covering the [required checks](#resolve-decisions-and-check-coverage). Combine closely related edits under one owner when a split would repeat the same investigation. Preserve explicit assignments and parallel work on independent items.
- [ ] **Send only relevant context.** Keep mandatory rules in every request. Let the coordinator scope optional guidance by role and stage. Reuse verified project facts with source revisions. Preview the relevant memory notes, file sections and dependency results for each recipient. Recheck changed sources and request missing context before proceeding. Never silently drop a user-selected input.
- [ ] **Keep exchanges short.** Ask workers to return the outcome, changed paths, check results, blockers and evidence references. Keep full logs local and send focused excerpts on demand. For a confirmed continuing session, send only new instructions and changed inputs. For a fresh session, send a self-contained [checkpoint](#dynamic-handoff-between-agents) with the applicable rules and reviewed evidence. Preserve full deliverables requested by the user.
- [x] Share an optional token budget between the simulated workers of a task, with a project default. Reserve each start in the same save, settle it once by the report and keep missing reports reserved across restarts. Ask before a raise.
- [ ] **Control spending.** Offer an optional token budget per task with a project default. When enabled, reserve estimated input and an output allowance in one operation shared by all workers. Include usage already reported and outstanding reservations. Queue work that can fit once reservations settle. If the request still exceeds the budget or has an incomplete estimate, offer to review optional context or revise the budget. Let active work finish and show any overrun. Label this a planning limit because usage can arrive late.
- [x] Show how many reported tokens belong to attempts that a retry or handoff replaced.
- [ ] **Reconcile usage.** Replace each reservation with reported usage once, including after restart. Keep missing reports visible and unresolved. Count retries and handoffs separately. Show cached input as a subset where reported and never assume a cache hit. Use [Compare runs](#find-and-compare-runs) to check total tokens, corrections and verification outcomes before claiming savings.

For example, a Flutter screen and Go API can share the approved API contract. Send widget examples only to the Flutter worker and query examples only to the Go worker. The independent tester receives the contract, acceptance examples and candidate revision.

### Live Task Steering

| Action | Effect on the running task |
| --- | --- |
| **Add Context** | Supply text, `@` references, files or images to help with the current assignment. |
| **Steer** | Correct an instruction within the approved scope. Show which earlier instruction it replaces. |
| **Pause** | Hold queued items and ask active workers to pause at the next safe checkpoint. |
| **Resume** | Continue from the confirmed checkpoint with the reviewed context and the next unfinished step. |
| **Replan** | Review changes to assignments, dependencies, write scopes or acceptance criteria through [Prepare](#prepare-before-execution). |

#### Choose who receives an update

- [ ] With **Coordinator** selected, the runtime uses coordinator rules and task dependencies to suggest recipients and plan changes. Review the proposal before forwarding anything. Keep this work local unless the user reviews and authorizes a planning agent. Never write task data to the shared coordinator.
- [x] **Selected Workers** targets individual instances, including two with the same role. **All Workers** lists every active or queued instance of this task at review time. Never silently include later replacements, new workers or another project.
- [x] Reuse `@` completion for running updates and completed Codex follow-ups. Review copied files and images on mock updates and reject a second send with the same review.
- [ ] Preview each recipient's exact text and attachments. Recheck references, file contents, adapter support, permissions and session identity before sending. If the selection or inputs changed, require review again. Keep updates out of exported history and save to Project Memory only by explicit choice.

#### Deliver and recover

- [x] Record the update before dispatch. Deliver revisions in order per recipient, including queued workers before their first step. Show **Queued**, **Sent**, **Acknowledged**, **Failed** or **Unconfirmed** per worker. Acknowledgement requires a receipt from the intended session. Verify compliance separately through the assigned checks.
- [x] Let completed read-only Codex workers receive a reviewed [follow-up](README.md#follow-up-on-a-completed-answer) in a fresh session.
- [ ] Use live input only where the adapter supports it. Otherwise offer a reviewed continuation in a fresh, linked session from the last verified [checkpoint](#dynamic-handoff-between-agents). Confirm the old writer has stopped first. If neither route is available, explain why and leave the update unsent.
- [x] Show **Pausing** while a worker finishes its current step. Show **Paused** only when the runtime confirms the worker has stopped at a safe checkpoint. Keep its workspace reserved and hold dependent items while unrelated work continues. **Resume** rechecks ownership, revision and capacity. **Cancel** and **Kill** take precedence and close pending deliveries to that attempt.
- [ ] Route changes to scope, dependencies or acceptance criteria through **Replan**. Show the difference from the approved plan, affected results and checks to repeat. Require review before applying it. Preserve unaffected work. An update cannot grant permissions, answer a request or approve an action. Retire approvals that no longer match the work.
- [x] After reconnect or restart, reconcile each delivery with its original task, attempt and session. Never replay an uncertain send, redirect it to a replacement or accept a result against superseded instructions.

### Task monitoring and interactions
- [x] Show tasks across all projects in the sidebar views defined in section 5. Identify the project on each task row.
- [x] Update task lists and badge counts as the runtime reports changes. Count each task once per view, regardless of the number of workers or requests.
- [ ] Normalize prompts into approval, confirmation, single choice, multiple choice, text, clarification, authentication, or unknown. Use the backend's authentication flow and keep credentials out of prompts and history.
- [x] Persist each mock request before displaying it. Record request, project, task, worker instance and session IDs, type, prompt and options, creation time, optional expiry, and status. Store outcomes without the reply text.
- [ ] Verify prompt and option sanitization before enabling interactive requests from real adapters.
- [x] Route mock replies to the originating instance, session and request. Validate options, reject stale or duplicate replies, show scoped errors and consult the runtime snapshot on reconnect. Never automatically replay an uncertain action.
- [ ] Reconcile interactive replies with each real backend before allowing another submission. Codex Ask and Plan currently run non-interactively.
- [x] Suspend only the affected operation and dependent work. Continue draining all output streams and processing events for other workers.
- [x] When a worker requests approval, block the requested action and show the project, task, worker, and proposed action alongside **Approve** and **Reject**.
- [x] Apply each decision only to the selected request. Rejecting a request prevents that action from running.
- [x] Cancel one worker by its instance and session ID without cancelling siblings. Hold its slot until the adapter confirms termination.
- [ ] Never infer approval from a timeout, generic confirmation, or unrecognized output. Surface unknown prompts for manual interaction when supported, otherwise show the blocker and recovery options.
- [x] Restore outstanding requests when the UI reconnects. Closing the UI leaves them pending until answered, cancelled or expired.
- [x] Allow a per-project simulation reply deadline. Preserve it across restarts and require a fresh answer after retry. Never use it to grant approval.

### Task timeline
- [ ] For each [context update](#live-task-steering), record the revision, author, time, targeted instances and each delivery outcome. Link to the affected plan, checkpoint and results. Preserve earlier entries when an instruction changes.
- [x] Show the recorded outcome and time for closed mock requests. Distinguish an approval decision from acknowledgement by the simulated worker. Keep unconfirmed approvals blocked across expiry and restart.
- [x] Record wait changes for dependencies, stopped ancestors and full worker slots. Link a start event to the receiving worker under each source attempt.
- [x] Link expanded events to current answers, read-only past requests, results and combined revisions. Preserve keyboard focus and outstanding drafts when returning.
- [x] Label unfiltered gaps of at least five minutes with phases recorded across the interval. Leave the cause unknown if no span covers it.
- [x] Show event icons, local 12 or 24 hour time, automatic following at the end, a count of unread matches and jumps to the first problem or latest event.
- [x] Group consecutive identical progress updates by worker, keeping separate timestamps and the complete copied text.
- [x] Record who delegated each work item, to which role, agent, model and account, when, and why. Save the reason in the same journal write as the event, because it cannot be reconstructed later.
- [ ] Record the time and reason for every wait, start, request, answer, retry, reassignment, account switch, integration, conflict, cancellation, kill, failure and completion. For a kill, also record which workers were stopped and when each stop was confirmed. Link each handoff to the worker that received it.
- [x] Show where each reason came from, such as the user, a plan, a worker's report or a Mandoor rule. Show **No reason recorded** for older events. Never invent a reason or present a worker's claim as verified.
- [x] Keep entries append-only. A correction or retry adds an entry and leaves the earlier one readable.
- [x] Keep the full timeline readable after the task ends, after a restart and after its role, agent or project settings change.
- [x] For projects with a history folder, add event times, roles, outcomes and the reasons Mandoor wrote to the task summary. Keep answers, text typed by users and worker messages in the local journal only.

### Remote access from a phone

Build a responsive web dashboard for the same user on a paired phone or browser. Keep access off by default. The first version uses HTTPS on a private network. Away from home or the office, connect both devices through a private VPN. The host must be awake, connected and running Mandoor. Closing the desktop window must leave remote access available during active work.

- [ ] **Pair on desktop.** In **Settings → Remote access**, select projects, scan a short-lived single-use QR code with the phone and confirm the matching device on desktop. Default to **View only**. Grant **Control** and **Approvals** separately per device and project. List last activity and let the user revoke one device or disable all access immediately.
- [ ] **Monitor.** Prioritize **Need Input**, **Need Approval** and failures. Show active tasks, assigned workers, progress, wait reasons, elapsed time, recent events and the last sync time. Offer opt-in alerts for requests, failures and completion on supported browsers. Use generic lock-screen text and open the matching item after authentication.
- [ ] **Control.** Support replies to input requests, **Add Context**, **Steer**, **Pause**, **Resume**, **Retry**, **Cancel** and **Kill** for eligible tasks or workers. Show the exact recipients and effects before sending. Apply the same review and stop-confirmation rules as on desktop. Explain unavailable actions.
- [ ] **Decide.** Show the exact pending request, worker, action, scope and consequences before **Approve** or **Reject**. Require fresh authentication for approvals and kills. If details cannot be reviewed safely on the phone, leave the request pending for desktop. Keep account setup, permission changes, deletion of worktrees and publication on desktop.
- [ ] **Recover.** On disconnect, mark the last snapshot stale and disable commands. Never queue offline actions. After reconnect, fetch current state and reconcile outstanding receipts before allowing another submission. A lost response stays **Unconfirmed** until the runtime verifies it.

### Supervision and recovery
- [x] Keep incomplete IPC reads and slow response writes off the scheduling thread. Bound concurrency and frame size. Test independent progress and recovery when replies go unread.
- [x] Track runtime heartbeat, Codex process health and last CLI event separately. Warn after the configured idle interval. Silence alone must never trigger termination or a retry.
- [ ] Respect backend rate limits. Use bounded backoff for safe transient retries. Never replay an operation with uncertain side effects automatically.
- [ ] Drain stdout and stderr concurrently with bounded display buffers. Keep control events and input available during output bursts or UI disconnection.
- [x] Persist state changes and ordered events together. Rebuild the task timeline, pending requests, and Dashboard from a consistent snapshot and subsequent events without double counting.

### Persistent sessions
- [x] Separate desktop UI from background execution runtime.
- [x] Keep agent sessions, worker instances, and coordinator workflows alive when the UI closes, quits, crashes, or is forcibly killed (including `SIGKILL` on Unix). Continuity must work without a shutdown callback or a connected UI.
- [x] The runtime owns backend processes, their I/O, and the coordinator's resolved instructions, queue, and progress. While the UI is absent, continue scheduling eligible work, collecting output, and recording events. Never stop the runtime for inactivity while work is running, queued, or waiting for a response.
- [x] Keep pending input and approval requests blocked until explicitly answered or expired. Continue independent work. UI loss cannot grant permission or cancel a task.
- [x] Reconnect to the same runtime and sessions on relaunch. Restore progress, output, pending requests, and work completed while away without starting a second coordinator, duplicating workers, or replaying submitted actions.
- [x] Persist task state and available backend session identifiers.
- [x] Distinguish active, interrupted, completed, failed, and cancelled sessions.
- [ ] Apply the recovery procedure below after a runtime crash, forced restart or unexpected power loss.

#### Recovery after unexpected power loss

- [x] Save durable local checkpoints for task, coordinator stage, worker and backend session IDs, queued work, pending requests, workspace ownership and the last confirmed action. Persist intent before an external side effect and record the confirmed outcome separately.
- [x] On the next runtime launch, validate the last complete checkpoint and replay subsequent committed events once. If state is incomplete or corrupt, preserve the evidence and show a recovery error. Never silently start from an empty history.
- [ ] Reconcile each session with its backend before resuming scheduling. Reattach to confirmed live work, offer **Resume** only where supported, and mark unknown outcomes **Interrupted** for user review. Preserve unresolved locks, reject stale replies and never replay an uncertain commit, approval, publication or other side effect.
- [x] Show recovered, interrupted and blocked work in **Sessions** with the last confirmed step and available actions. Local work cannot progress while the machine is off.

### Task history
- [x] Support a local folder as the history destination.
- [x] Keep history local by default. Require explicit opt-in for each project before exporting its history to a separate Git repository. Reject the coordinator checkout, its subdirectories, and its remote as history destinations. Never sync the runtime journal.
- [x] Store readable task summaries and structured metadata; log retention is configurable in a later iteration.
- [x] Preserve local history if a Git commit fails. Show the error and retry.
- [ ] Push history to a remote only after explicit approval. Preserve local history and show sync status on failure.
- [ ] Never commit credentials, secrets, or sensitive raw logs by default.

#### Find and compare runs

- [x] In **All Tasks**, search local records by project, brief, task ID, role, attempt ID or recorded commit, and open the matching attempt.
- [x] Open the exact timeline event by its ID, also after a retry or handoff. Let the user choose if more than one timeline shows it.
- [x] In **All Tasks**, search local records by project, task ID, role, attempt ID or recorded commit. Show matching attempts first with the rest of the task available. Open the exact timeline event by ID, even after a retry or handoff. Label ambiguous older records and let the user choose. Search works with Git history export off.
- [x] **Compare runs** shows two ended runs of one project side by side: changed inputs first, then results, time and tokens. Missing token reports are named and never counted as zero.
- [x] Only show differences in time and tokens when the brief, base revision, required checks and execution mode match and both runs finished. Otherwise name what differs.
- [x] **Compare runs** shows two completed runs side by side. Start with changes to the brief, revision, workflow, worker instructions, agent and model. Link checks, corrections and wait times to their evidence. Use the [existing usage rules](#worker-performance-and-cost) for tokens and cost.
- [x] Only calculate performance differences for the same project, brief, base revision, required checks and execution mode. Explain missing or mismatched inputs. Keep mock and live measurements separate. A comparison alone cannot establish that a prompt change caused a better result.

## 4. Proposed architecture

Keep the initial architecture small and modular:

- GPUI desktop client: presentation and user interaction.
- Background runtime: task lifecycle, worker execution, session ownership, and coordination.
- Agent adapters: normalize backend events and route responses to the correct session. Prefer native protocols or structured streams. Use a PTY only for backends that require terminal interaction.
- Storage: persistent local state, configuration loading, and history export/sync.

A per-flavor process owns task execution. The client exchanges JSON over a local AF_UNIX socket, using uds_windows on Windows. The initial event journal is stored in a private, atomically replaced JSON file and replayed on startup. Only the runtime writes this journal. Journal v4 saves each worker context over 128 bytes once, under its SHA-256, and checks it when loading. It also checks the committed event count, CRC32 of the event array and ordered event IDs, and names the build that wrote it. It reads valid v1 to v3 history and upgrades on the next write. Raise the version for every change of a saved event. The runtime reserves a slot between approval intent and confirmation. A missing confirmation leaves an interrupted mock session for manual review. No uncommitted staging file is replayed.

### Remote access architecture

The browser connects to a dedicated HTTPS service on the host. The service exposes only permitted views and actions through the existing runtime. Keep the local IPC socket private. The runtime remains the sole writer. Neither the browser nor `mandoor-coordinator` holds provider credentials or needs direct access to a repository.

- [ ] Bind only to the selected private interface. Enforce authenticated sessions, expiry, revocation, origin checks, request forgery protection and rate limits. Validate device, flavor, project and action on every request. Keep pairing secrets out of logs. Follow OWASP guidance for [session management](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html).
- [ ] Bind each command to a unique ID, its target, the expected task or request version and an expiry. Recheck the exact action at execution. A simultaneous desktop and phone response can resolve the request only once. Record device, action, time and outcome locally without message bodies or secrets. See [OWASP transaction authorization](https://cheatsheetseries.owasp.org/cheatsheets/Transaction_Authorization_Cheat_Sheet.html).
- [ ] Send only the fields needed for each screen. Exclude raw journals, provider streams, private checkpoints and file contents by default. Never expose a shell, arbitrary filesystem access or a generic IPC proxy. Turning remote access off leaves local tasks running.

### Internationalization (i18n)

Ship **US English (`en-US`)** as the only locale in dev and prod, regardless of the system language. Use it as the default and fallback when more locales are added. Defer translations and a language picker.

- [ ] Bundle one message catalog organized by feature under `assets/i18n/en-US/`. Share common actions across screens. Give each message a stable key based on its purpose, such as `tasks.start` or `preflight.ready_count`. Keep the locale choice and lookup in one place so adding a language later requires no changes to individual views.
- [ ] Put every new or changed user-facing string from Mandoor in the catalog from the start. Include menus, buttons, placeholders, tooltips, accessibility labels, notifications, errors, timeline messages and CLI help. Treat user text, project names, paths and provider output as data. Preserve their language and apply existing privacy rules. Keep agent instructions and protocol tokens separate from display text.
- [ ] Store complete messages with named arguments. Select plural forms using the count. Avoid joining translated fragments or adding suffixes such as `worker(s)`. Share formatters for numbers, dates, times and durations. Preserve the system time zone and 12/24-hour clock preference.
- [ ] Use typed identifiers for state, checks and actions. Format messages at the point of display. For example, show **Canceled** for `Status::Cancelled` while keeping its stored value unchanged. Wording changes must leave IPC, YAML metadata, journal replay and existing history intact. Keep older recorded messages readable as written.

### YAML configuration v1

- Use YAML for files users edit, including new configuration files. Keep runtime messages and the private event journal in JSON. Preserve Markdown for instructions, rules and worker roles.
- Store `settings.yaml` outside both repositories in the flavor's platform-specific settings directory. Use `schema_version: 1`, `coordinator.source` set to `local` or `git`, and an absolute `coordinator.path`. A `git` source also stores `coordinator.url`, and its path is the fetched copy. Both flavors may explicitly select the same checkout. See the [examples and platform paths](README.md#yaml-configuration).
- Optional `codex_cli` is the absolute machine-local executable path. Omit it to disable Codex. Optional `idle_warning_seconds` is a positive integer and defaults to 120. Never store login credentials in the manifest or in project settings.
- The shared checkout contains `coordinator.yaml` with `schema_version`, `name`, `instructions`, ordered `rules` paths, `workers_dir`, and an `agents` list. Resolve paths inside the selected root. The starter uses `agent.md`, `rules.md`, `SDLC.md`, `ORCHESTRATION.md` and `worker/*.md`. Further workflow documents may be referenced from instructions.
- Resolve each file in order of precedence from `.yaml` to `.yml` to legacy `.json`. If a file exists but cannot be validated, report the error and block new launches. Never fall back to a stale file after a parse failure. Save local selections atomically in YAML and keep existing `.yml` filenames. Reading a legacy file leaves it untouched. Only a maintainer editing the shared repository migrates its manifest.
- Discover roles from Markdown files directly in `workers_dir`. Use the filename stem as the stable ID and the first H1 as the display name. Treat renaming an ID as a reference change. Never hardcode role names or the number of roles in the UI.
- Agent profiles contain a unique `id`, `name`, supported `adapter` ID, optional default `model` and optional ordered `models` list of distinct model IDs. Suggestions do not authorize a model or limit manual IDs. An empty array is valid for setup. Require a usable agent for execution. Keep executable paths and authentication machine-local. A new protocol requires its own adapter.

Resolve overridable fields from coordinator defaults, then project defaults, project worker settings, and finally explicit task assignments. Merge instructions in that order with clear source labels. Permissions remain subject to the most restrictive applicable policy. If an inherited role disappears, flag the missing reference and offer reassignment or conversion to a local role before starting new work.

Writing workers in Git projects use separate worktrees by default. Use one writer at a time when worktrees are unavailable. The runtime owns their creation, integration and removal. Read-only workers need no worktree unless they must run checks on a specific revision.

### Coordinator repository layout

Keep the existing root files and flat role discovery. Add optional resources to the starter repository as the loader gains support for them.

```text
mandoor-coordinator/
├── coordinator.yaml
├── agent.md
├── rules.md
├── SDLC.md
├── ORCHESTRATION.md
├── worker/          # Role instructions, one Markdown file per ID
├── skills/          # Group reusable instructions by domain
│   ├── mobile/
│   ├── frontend/
│   ├── backend/
│   ├── desktop/
│   ├── database/
│   └── testing/
├── workflows/       # YAML presets with work items and dependencies
├── templates/       # Brief, decision and handoff templates
├── checklists/      # Evidence required for each kind of work
├── policies/        # Declarative restrictions
└── tests/           # Synthetic projects, briefs and expected plans
```

- [x] Extend the versioned manifest with references to these resources. Resolve stable IDs and paths inside the coordinator root. Reject duplicate IDs, missing references, cycles, unsupported versions and paths that escape the root. Load existing v1 configurations unchanged. Recheck definitions and module evidence at launch. A change invalidates the review. Pin the reviewed definitions for running tasks.
- [x] Provide a local **Validate coordinator** check and a **Simulate workflow** preview using the same loader and planning rules as the app. Show selected roles, skills, dependencies, parallel groups, checks and permission conflicts without calling a provider, starting workers, executing repository code or writing to either checkout.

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
- Use one form layout on every screen. Labels, help text, errors, field widths, spacing and the position of primary and secondary buttons stay the same from form to form. Place them where users of Togok, Gitok and common desktop apps expect them.
- Keep every control and its text **in the same position** when a value changes. Switching a toggle, selecting an option or updating a count never moves, resizes or rewraps the label, the control or anything beside it. Keep a toggle's label constant and show its state in a separate space sized for the longest state, so **On** and **Off** take the same width. Reserve room for check marks, badges and status text that come and go, and use fixed-width digits for changing numbers. Selection, hover and focus may change colors but never font weight, border width or padding.
- Fields, hints and errors revealed by a choice open below the control that caused them. Only the content after them moves down, and the control stays under the pointer.
- Every field for long text, such as the task prompt, work item instructions, project context and memory notes, must **scroll** inside the field and let the user **resize** its height by dragging. Long text never pushes the form's action buttons out of reach.

### Project selection

- [ ] Replace the wrapping project buttons in **New Task** with one searchable single-select combobox for **Ask**, **Plan** and **Task**. Reuse it wherever the user chooses one project, including the Workers scope selector. Keep true multi-project selections in a multi-select combobox.
- [ ] Show the current project when closed. Search locally by name or folder path, ignoring case. Show enough of the path to distinguish duplicate names and select by stable project ID. Keep the list scrollable at a fixed maximum height. Offer **Add project** for an empty catalog and **Clear search** for no matches.
- [ ] Filtering, keyboard navigation, Escape and selecting the current ID preserve the project and draft. Switch only on Enter or explicit selection. Confirm before replacing edited assignments or carrying draft content to another project. Keep the prompt and attachments visible for review and resolve `@` references against the new root. Clear recalled memory, apply the new project's defaults and invalidate prior reviews. Never send context during a switch.

### Agent selection

- [ ] Replace free-text **Default agent ID** in Projects and **Agent ID** in worker and task assignments with a searchable single-select combobox. Search by name or ID and accept only listed choices. Show the inherited choice and its source where applicable. Keep **Mock (simulation)** clearly labeled.
- [ ] Show locally usable agents first. Distinguish **Ready**, **Preview only**, **Needs setup** and **Unavailable** using local checks and supported modes. Explain disabled choices and offer **Manage agents** and **Refresh**. Opening the list never signs in or sends a prompt.
- [ ] On selection, refresh model and account choices. Flag incompatible values and invalidate the old launch review. If a saved agent disappears, retain its ID with a warning and require a replacement or restored setup before running. Never silently switch to another profile or Mock.

### Markdown viewing and editing

- [ ] Use a compact **View | Edit** selector for editable Markdown in task briefs, worker instructions, project context and memory notes. Open saved content in **View** and new drafts in **Edit**. Show read-only Markdown such as agent answers and resolved instructions in **View** only.
- [ ] **View** renders the current draft with headings, emphasis, lists, checkboxes, links, tables, quotes, inline code and fenced code blocks. Hide formatting markers and preserve literal text inside code. Keep logs and terminal output as plain text.
- [ ] **Edit** exposes the original Markdown source. Switching modes preserves unsaved changes, cursor position and selection. Only an explicit save or submission applies edits. Previewing never runs code, fetches remote content or changes what the agent receives.

### New Task

Start with the [project selector](#project-selection), the goal and the next action. Keep the execution label, important decisions and costs visible. Put worker assignments, models, dependencies and technical checks under **Advanced**. Link a blocker to its exact control even when the section is collapsed.

Place a single-choice segmented control **Ask | Plan | Task** above one shared prompt. Keep the project and draft when switching modes. Show a short description and a primary action matching the selected mode.

In **Plan** and **Task**, offer a workflow preset and **Simulate workflow**. Let the user inspect module evidence, edit worker and skill selections and see each context budget. In **Task**, show the effective autonomy level and required approvals before **Start task**.

| Mode | Result | Primary action |
| --- | --- | --- |
| Ask | Answer a question using permitted project context. Cite relevant files when useful. | **Ask** |
| Plan | Propose steps, affected areas, risks and acceptance checks. Stop after presenting the plan. | **Create plan** |
| Task | Review the scope, workers, agents, models and permissions, then run the applicable SDLC steps. | **Review task** → **Start task** |

Use project defaults and keep assignment details collapsed until needed. In **Task**, select roles in a multi-select combobox and use **Add instance** to repeat a role. Each instance keeps its own agent and model.

Show the full role path in suggestions and search results. Let the user change the suggested role for each work item before launch. A change requires a fresh review of the effective instructions and permissions.

In **Edit assignments**, give each work item a write scope and choose what it **Waits for** in a multi-select combobox. An empty selection starts immediately. Show items that start together as one group, with the reason beside every waiting item. Task details show each item's branch, base commit, changed files and integration status, with an action to open its worktree.

Typing `@` opens a searchable list of files in the selected project below the prompt. Arrow keys move, Enter inserts the file and Escape closes the list and keeps the typed text. Show references, pasted images and attached files as removable items below the prompt, with a thumbnail for each image. Offer **Attach file** beside the prompt for files from any folder. Keep these items when switching modes. Changing the project keeps attachments and flags `@` references that do not exist in the new project.

Allow a user to carry an answer into **Plan** or a plan into **Task** as an editable draft. Switching modes or carrying context forward never starts work. Invalidate any previous launch review when the mode or scope changes.

Under **Project Memory**, show a compact list of relevant decisions with their sources and any stale references. Let the user exclude entries from the current brief, correct a decision or continue without memory. Keep interview answers in the editable brief until confirmed.

For the proposed [Prepare workflow](#prepare-before-execution), put unresolved decisions first in the [review summary](#review-changes-before-starting). Selecting a criterion shows its owner, parallel work, dependencies and planned check. In task details, use the same list to open actual results in the timeline.

Offer **Simulate workflow** and **Save draft** without leaving the review. For a shared input, select **Show dependents** to trace its consumers through to the final checks. After launch, use the same view to explain which results a proposed change would invalidate.

### Task details → Results

For **Task**, put a compact [Results](#review-task-results) summary above the timeline. Lead with the next decision, for example “2 of 3 required checks passed. The CSV export missed 5 orders. Review the failed check.” Open the check to compare revisions or return the work for correction. Collapse passed checks and show [follow-ups](#project-follow-ups) separately. Build the summary locally without another agent call.

### Task details → Live Task Steering

Offer **Add Context** and **Steer** from the task and each worker. Open a task update with **Coordinator** selected and a worker update with that instance selected. Reuse the New Task editor for references and attachments. Show **Review update** → **Send update**, the delivery method and each recipient's status. Keep this editor separate from **Need Input** and **Need Approval**.

Show **Pause** or **Resume** beside the affected work and **Replan** beside the plan. Explain unsupported controls and show the last confirmed checkpoint. Keep **Kill** available separately.

### Task details → Switch agent

Show **Switch agent** on the affected work item. Preview the source and destination agents, the last verified step, the context to share and the next action. Explain missing context or incompatible permissions before enabling **Continue from checkpoint**. Keep the original attempt accessible from the timeline.

### Task details → Kill

- Show **Kill task** in the task details and the **Running** list, and **Kill worker** on each worker, its open requests and its instance on the Dashboard. Keep it in the same place while the task runs, apart from **Approve** and other routine buttons.
- Ask for one short confirmation that names the task and the workers that will stop. Never require a reason or typed text first, since the agent keeps working in the meantime.
- After the kill starts, offer an optional reason: **Did not follow instructions**, **Made things up**, **Changed the wrong files**, **Stuck** or the user's own words. Add it to the timeline.
- Show the progress of each worker as **Stopping**, **Killed** or **Kill not confirmed**. Use text and an icon, not color alone.
- When all stops are confirmed, show what changed and offer **View changes**, **Restart with corrections** and **Discard changes**. Discarding needs its own confirmation that lists what will be deleted.
- Support the keyboard and screen readers. If the runtime is disconnected, say that the kill was not sent and never imply that the agent stopped.

### Task timeline

Show a **Timeline** in the details of every task, running or finished. **All Tasks** with its filters is the way to find older ones.

- Open in **By phase**. Each bar represents one worker's time. Combine repeated intervals into one segment per phase, always in the same order. Align the **Working**, **Waiting** and **Waiting for you** duration columns with the matching green, gray and amber labels.
- Switch to **By time** to compare workers on a shared axis with local start and end times. Preserve the original order and duration of every interval, including work resumed after a wait. Keep filters and the event list unchanged when switching.
- Show **Elapsed** as hours, minutes and seconds, including runs longer than a day. Stop at the final task outcome. **Combined worker time** sums each phase across workers, so parallel work can exceed elapsed time. Add milliseconds before displaying whole seconds. Use **<1 s** for positive intervals under one second and a dash for an unused phase.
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
| Work interrupted, a worker lost its session or a kill is not confirmed | One muted low note | On |
| Account out of credit or quota | Same as Need Input | On |
| Task started, cancelled or killed, or update available | A light tick | Off |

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

### Mobile web dashboard

Use the shared [en-US catalog](#internationalization-i18n). Open on **Needs attention** with a project filter, then show **Running** and **Recent**. Tap a task for a compact timeline and worker actions. Display the host, flavor, connection status and last update. Keep **Kill** away from routine controls. Support touch, keyboard and screen readers at phone widths.

### Settings → Updates

Show the installed version and **Check for Updates**. When a newer compatible release is available, mark **Settings** in the sidebar and show the target version, release notes, **Update Now**, and **Later**. Choosing **Later** leaves the update available in Settings. Show progress during checks and installation, disable duplicate actions, and distinguish an up-to-date result from a failed check with **Retry**.

### Workers

Open **Management → Workers** in **Hierarchy** view. Place the scope selector and search above a collapsible tree. Search by name, ID or path and expand matching branches with their ancestors visible. Offer **Expand all**, **Collapse all** and filters for source and enabled state. Clearing a filter restores the previous expansion and selection. Support arrow keys to navigate and expand branches.

In a project, show the source and enabled state on each row. For example, the user can see that Riverpod Developer belongs to this project and still inherits the rules of Mobile Developer.

```text
Developer                         Inherited    On
├── Backend Developer             Inherited    On
│   └── Go Developer              Inherited    On
└── Mobile Developer              Inherited    Off
    └── Flutter Developer         Customized   On
        └── Riverpod Developer    Local        On
```

Show a breadcrumb and the selected role's details beside the tree. Label the source of each instruction and restriction. Let users switch between the role's own instructions and the full resolved preview. In project scope, offer **Customize**, **Add specialization**, **Change parent** for local roles and [**Enhance with prompt**](#enhance-with-prompt) without leaving the selected branch.

### Project settings → Workers & Capabilities

Show [enabled and recommended workers](#project-worker-selection) first, with the remaining roles under **All workers**. Use a searchable multi-select combobox for the project's enabled workers and keep each role's **Worker enabled** toggle in sync. Limit **Default workers** to enabled roles.

1. **Project context** holds shared conventions, special handling, and selected reference files for this project.
2. **Workers** lists inherited, customized and local roles with their enabled state and agent/model assignments. Provide **Add Worker**, **Customize**, **Duplicate**, **Reset to inherited** and **Remove** where applicable. Removing a local role shows affected assignments first. Disabling a role removes it from new assignment choices in this project only.
3. **Capabilities** shows the selected worker's effective capabilities, their source, and why a setting is unavailable. For operations the adapter can enforce, allow a project or worker to require approval or deny the operation. Block launch if a required restriction cannot be enforced.
4. **Preview** shows the exact resolved instructions, references, agent, model, and restrictions before saving or starting a task. Task creation offers only enabled roles belonging to the selected project.
5. **Project intelligence** lists detected technologies and their sources per module. Allow refresh and corrections. Show the project autonomy limit, enabled skills and per-worker context budgets alongside the applicable settings.

Open the [worker tree](#workers) with this project selected. Preselect the current role as the parent for **Add specialization**. Use a searchable parent combobox that shows full paths. Keep disabled roles visible here so users can enable them again with a toggle. Store local roles, agent and model choices only in this project's settings. Show full paths in **New Task** when role names match.

For example, Web can customize Tester to use browser fixtures and add a local Accessibility Reviewer. API can keep the inherited Tester and add instructions for contract tests. Neither project receives the other's prompts or reference files. Both local and inherited instances count toward their own project's Max Workers.

### Dashboard

Show the same live task counts as the sidebar. Selecting a count opens the matching task list. Offer setup when the coordinator or first project is missing and mark stale data during disconnection.

- **Overview** opens **By project** with one compact row per project, worker counts by status and occupied slots against **Max Workers**. Prioritize approvals, input, failures and interruptions. Group idle projects behind a disclosure while work is active. Expand a project to open individual workers or project settings.
- **By worker** groups the same instances by role across projects. Show the [role path](#worker-hierarchy), project and task for each instance. Keep same-named local roles separate. Switching groups preserves filters and the focused instance. Count a task once in the sidebar even if several workers need input.
- **Since your last visit** summarizes new decisions, failures, handoffs and completed checks since the last desktop review. Show unresolved requests first, including older ones. Open an exact request or event. **Mark as seen** advances a local marker only through the displayed events. It never answers a request, acknowledges a failure or hides a pending decision. On reconnect, wait for a fresh runtime snapshot and deduplicate events by ID.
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

Use Togok's search and return behavior in **Overview** and [All Tasks](#find-and-compare-runs). **Cmd+F** on macOS or **Ctrl+F** elsewhere focuses search. **Back** restores the query, grouping, expanded rows, scroll position and keyboard focus. If a worker ended while the details were open, link to that attempt in the timeline.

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

### Coordinator roadmap

This track can start alongside adapter work. The first milestone needs no live provider.

| Priority | Owner | Deliverable |
| --- | --- | --- |
| P0 | `mandoor-coordinator` | Starter worker specializations, skill library, ten workflow presets and synthetic test cases in the [repository layout](#coordinator-repository-layout). |
| P0 | Mandoor | Load and validate coordinator resources, preview an editable plan and pass [coordinator tests 1–3](#coordinator-acceptance) offline. |
| P1 | `mandoor-coordinator` | Extend the Flutter and Go example with optional named inputs, outputs, acceptance examples and exclusive test resources. Include synthetic expected plans. Keep private decisions and runtime state in Mandoor. |
| P1 | Mandoor | [Rehearse edited plans](#rehearse-the-plan) and [track shared inputs](#track-shared-inputs-through-execution). Keep existing presets and manual tasks usable without new fields. |
| P1 | Mandoor | Project intelligence, context management, [agent communication](#agent-communication) and [autonomy levels](#autonomy-levels). |
| P1 | `mandoor-coordinator` | Separate mandatory shared rules from optional role and stage guidance. Define concise worker reports for [token efficiency](#token-efficiency). Keep existing unscoped rules mandatory. |
| P1 | `mandoor-coordinator` | Supply plain-language interview examples, technical recommendations with reasons and checks users can try. Mandoor presents them in the [guided workflow](#guided-workflow) and enforces permissions. |
| P2 | Mandoor | [Worker performance evaluation and token and cost optimization](#worker-performance-and-cost) using comparable runs. |

### Phase 1 — Foundation
- [ ] Establish the [en-US catalog and message lookup](#internationalization-i18n) now. Migrate shared controls, status labels and preflight checks first. Move the remaining text feature by feature as part of development, including the status icon menu, timeline and CLI.
- [ ] Check the catalog in CI for duplicate keys, missing messages and mismatched arguments. Check new UI changes for hardcoded display text during review.
- [x] Apply searchable multi-select controls and labeled switches to project and assignment forms. Test keyboard operation in both macOS palettes.
- [x] Reach and activate every sidebar link, button and form control with the keyboard on macOS. Keep Tab from being trapped in multiline fields.
- [ ] Check visible keyboard focus, file selection and state readability in both themes on each native desktop.
- [x] Build the three **New Task** modes with the mock adapter. Test draft preservation, read-only behavior and explicit launch.
- [x] Verify the full answer-to-plan-to-task flow through the desktop, including edits before review.
- [x] Load the 12 starter roles and their shared SDLC and independence instructions in dev and prod.
- [ ] Verify status icon appearance, open, close and quit behavior in both flavors on each native desktop, including Linux without a tray host.
- [x] Keep the runtime and reported results through a failed journal write. Stop only the worker whose step cannot be recorded.
- [x] Version the local protocol and the journal. Keep sample journals of earlier builds in the tests.
- [x] Save each worker context once and refer to it by hash. With four workers per task and 15 KB of instructions, the journal for 500 tasks fell from 33.5 to 2.7 MB and one save from 47 to 29 ms.
- [ ] **Proposed.** Send the window only what changed. It still receives every context in full, 32.3 MB for the same 500 tasks. Measure again before choosing compaction or a database.
- [x] Write a log with times and a size limit, record panics, and filter well-known key formats at one point before adapter output reaches the journal. The size is only checked when a runtime starts. Errors of the window itself are not in this log yet.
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

**Claude Code and Hermes Agent share the highest priority for new integrations.** Start both alongside ongoing Codex work. Defer Cursor and other new adapters until both priority integrations have been tested.

- [ ] Introduce [guided first use](#start-from-an-idea) with local drafts, a sample simulation, setup guidance and explicit execution labels. Explain permissions, privacy, cost and background work before requesting a decision. Test with fixtures while live adapters remain restricted.
- [ ] Replace project buttons in New Task with [project search](#project-selection). Verify selection with [50 projects](#project-search-acceptance) before extending the control to other screens.
- [x] Declare the abilities of each adapter in `src/adapter.rs`. The engine asks for an ability, and a new adapter starts with everything switched off. One test asks the same questions of every adapter, and another refuses name comparisons in the shared code.
- [x] Normalize requests, tool use and reported file changes across external adapters. Exercise the read-only policy with one suite of synthetic stream recordings for Codex, Claude Code and Hermes Agent.
- [ ] Add [token estimates](#token-efficiency) to preflight and normalize reported usage per request. Verify partial reports and cached input with adapter fixtures before using live data.
- [x] Review and send a fresh, linked read-only follow-up for completed Codex Ask and Plan answers. Verify using the Codex fixture only.
- [x] Build **Project Memory** for new tasks. Save confirmed notes locally, retrieve relevant ones across restarts and flag changed references before use.
- [x] Add the conditional **Product Owner interview** to Plan and Task for marked gaps. Reuse confirmed decisions.
- [x] **Proposed Prepare workflow.** Extend the mock review with editable criteria, owners and checks. Validate a direct Task and a draft carried over from Plan using the same rules.
- [ ] **[Live Task Steering](#live-task-steering).** Build single-worker updates, pause and resume on the mock. Test delivery receipts, unsupported input and restart recovery with CLI fixtures before enabling each adapter.
- [x] Support separate per-flavor CLI setup, version and option checks, optional sign-in diagnostics and local Ask and Plan context previews for both priority adapters. Keep dispatch disabled in this phase of testing.
- [x] Connect both priority adapters to a test-only runtime with CLI fixtures. Cover the review binding, reconnection, cancellation and runtime loss without duplicate prompts.
- [x] Check Hermes gateway policy and cancellation receipts offline and reject changes to the isolated Claude fixture directories.
- [x] Exercise an empty installed Hermes gateway session and reconnect without a prompt. Verify the Claude trial environment and its isolated sign-in check with fixtures.
- [x] Verify the signed-out Claude status in an empty macOS sandbox and reject missing discovery lists during fixture trials.
- [x] Check the installed Hermes resolver for reuse after reconnect and reject reconstruction on a cache miss in the test runner.
- [x] Compare the installed agent inventory with a loaded session on a minimal Hermes runner. Check queued cancellation and a simulated interruption across reconnect.
- [x] Exercise the installed Hermes WebSocket handler, pin the agent through an offline turn and recover lost admissions without re-submitting.
- [x] Probe Claude plugin and MCP discovery offline on macOS. Refuse enabled plugins and incomplete discovery in fixture trials.
- [x] Check Claude control responses offline and reject incomplete discovery, hooks, agent inventory and model or permission changes in fixtures.
- [x] Check Claude control replies for unverified policy, remote control defaults and existing work. Exercise an offline Hermes child constructor and restart the owner after process loss.
- [ ] Integrate **Claude Code**. Verify setup, authentication, model selection and reviewed read-only **Ask** and **Plan** runs.
- [x] Exercise the installed Hermes scheduler up to managed worker launch and verify an uncertain claim after an offline owner change.
- [ ] Integrate **Hermes Agent**. Verify setup, authentication, model selection and reviewed read-only **Ask** and **Plan** runs.
- [ ] Test each adapter independently for cancellation, UI reconnection and recovery. Report unsupported capabilities and keep affected actions disabled.
- [x] Build **Kill task** and **Kill worker** on the mock. Cover every state that has not ended, a running merge check with a child process and a runtime restart during the kill.
- [x] Verify **Kill task** and **Kill worker** with CLI fixtures for Codex, Claude Code and Hermes Agent, including a child process and a lost runtime.
- [x] Let a new runtime end an external process that survived a kill. Verify its identity first, so that a reused process ID is never stopped.
- [x] Verify the surviving process check natively on Linux. Keep **Task** disabled for an adapter whose stop cannot be confirmed.
- [x] Add `@` file references, pasted images and attached files to the **New Task** prompt in all three modes on the mock.
- [ ] Enable attachments for each real adapter after verifying its CLI support. Codex currently receives `@` text references only.
- [x] Implement reviewed Codex CLI Ask and Plan with preflight, monitored processes and bounded JSONL. Exercise the adapter with an isolated CLI fixture.
- [x] Verify live Codex sessions with synthetic context and explicit provider consent. Record CLI version, platform and results without capturing private prompts or credentials.
- [ ] Verify each real adapter enforces the selected mode through launch and recovery before enabling that mode.
- [ ] Test cold-start recovery for each real backend. Verify reconnection, supported resume, interrupted sessions, uncertain side effects and workspace locks.
- [ ] Implement task creation, preflight, concurrency limits, and workspace protection before enabling concurrent writes.
- [ ] Integrate one real adapter end-to-end with streaming, input, approvals, supervision, cancellation, and recovery.
- [x] Verify that a real Codex Plan completes on the same backend session after forced UI termination on macOS arm64 dev.
- [ ] Repeat the forced UI termination test on other platforms and for each new adapter before declaring support.
- [ ] Verify dashboard updates, request delivery, and recovery across UI reconnection and runtime restarts.

### Phase 3 — Parallel multi-agent orchestration

This phase covers parallel orchestration and dynamic handoff between agents. Complete the steps in order, since each one relies on the previous. Steps 1–5 need no live provider.

- [x] **Step 1, scheduling.** Replace stage-wide waits with dependencies between work items on the mock. Keep stages as a shortcut, read older journals, persist handoffs across restarts and prevent self-approval.
- [x] **Step 2, worktrees.** Create, recover and clean up worktrees in disposable repositories, using a local fixture that writes files. Cover uncommitted changes, projects without Git and submodules. Allow parallel writers in the workspace launch check only after these tests pass.
- [ ] **Step 3, integration.** Combine items on the task branch, route conflicts to a Developer instance, verify the combined revision and tie release decisions to its commit.
- [ ] **Step 4, timeline.** Show when and why each work item was delegated, waited, ran and ended, for current and past tasks. Record reasons as steps 1–3 add their events, then build the view on the mock. Check the layout against the readability rules before calling this step done. Read older journals without reasons.
- [x] **Step 5, planning.** Turn a **Plan** result into editable work items with write scopes and dependencies. Show the parallel groups and waiting reasons in the review.
- [x] Extend Step 5 with [Check project](#check-project) and [review changes before starting](#review-changes-before-starting). Start with one local Flutter and Go fixture and the mock adapter.
- [ ] Extend Step 5 with guided recommendations and advanced overrides on the same draft. Connect [outcome progress and recovery](#understand-and-control-the-work) to actual runtime events. Test [result previews and visual revisions](#try-and-revise-the-result) with sample artifacts before enabling supported live previews.
- [ ] Extend Step 5 with [smaller teams and scoped context](#token-efficiency). Test concise handoffs and parallel budget reservations on the mock. Compare against the original plan in Step 8 using the [token efficiency checks](#token-efficiency-acceptance).
- [x] **Proposed after Step 5.** Test a changed shared input first. Then [check coverage](#resolve-decisions-and-check-coverage) and rehearse the edited plan offline. Exercise [resource conflicts](#shared-files-and-test-resources), attempt limits and [draft recovery](#save-and-resume-a-draft) on the mock using the [Prepare resilience checks](#prepare-resilience-acceptance).
- [x] **Proposed follow-up to Step 5.** Link each criterion to its evidence and simulate [returning failed work for correction](#how-the-runtime-coordinates-the-work). Test recovery before using a live adapter.
- [x] **Proposed after Step 5.** Build [Results](#review-task-results) from recorded evidence first. Then test [failure comparisons and repeated corrections](#investigate-failed-checks) on disposable Git repositories with the mock. Run [checks 1–3](#task-results-and-follow-up-acceptance).
- [ ] **Live Task Steering across workers.** Add coordinator routing, selected and task-wide updates, checkpoint continuation and reviewed replanning. Run the [steering scenarios](#live-task-steering-acceptance) on the mock before testing mixed agents.
- [x] **Worker selection.** Resolve configured [worker specializations](#worker-specializations), suggest a role per work item and verify user overrides, delegation and handoff with the mock agent.
  - [x] Verify [Godot role selection](#game-development) in a project with separate game and backend modules.
- [ ] **Starter coordinator specializations.** Verify the [P0 coordinator definitions](#coordinator-roadmap) in a Flutter and Go project. Test the preset and specialist assignments separately from the app's existing role selection support.
- [x] **Kill and restart.** Extend the Phase 2 kill to parallel work. Keep the killed worktree apart, hold only its dependents, stop merges safely and add **Restart with corrections** and **May be off track**. Complete this before Step 6.
- [ ] **Step 6, real Task execution.** Prioritize Claude Code and Hermes Agent. Continue Codex verification independently. Enable **Task** for each adapter once it passes the Phase 2 checks for writes, approvals, kill and recovery. Start with two writers in separate worktrees in a disposable project.
- [ ] **Step 7, mixed agents.** Run Claude Code and Hermes Agent together on one task first. Extend coverage to Codex, multiple instances of the same role and workers across projects. Enable native subagents per adapter after verification.
  - [x] Test checkpoint transfer between two simulated agents.
  - [ ] Verify Claude Code → Hermes Agent and Hermes Agent → Claude Code with the approved context and a fresh destination session.
- [ ] **Step 8, evidence.** Run the same set of sample tasks sequentially and in parallel. Record elapsed time, tokens, conflicts and defects before making any speed claim.
- [x] Verify Codex account selection, independent sign-in checks, quota detection and reviewed recovery with CLI fixtures before testing additional live accounts.
- [ ] Verify multiple live logins and reviewed account switching where supported, prioritizing Claude Code and Hermes Agent ahead of Cursor and other providers.
- [x] Verify workspace isolation, concurrency limits, and mixed approval and input queues under load with the mock and disposable Git repositories.

### Phase 4 — Configuration and history
- [ ] Reuse [project search](#project-selection) across single-project selectors. Remember whether advanced controls are expanded locally. Opening them must preserve the current draft and permissions.
- [ ] Add [project version history](#return-to-an-earlier-version), reviewed recovery and a return summary. Link verified results to instructions for applying, packaging and sharing them.
- [ ] Add [agent selection](#agent-selection) and [project worker selection](#project-worker-selection). Preserve existing configurations and test new projects with the [CSV and agent selection checks](#project-setup-acceptance).
- [ ] Expose optional [token budgets](#token-efficiency) in project settings and task review. Show estimated and reported usage separately in task history and run comparisons.
- [ ] **Proposed.** Add private [project follow-ups](#project-follow-ups) and linked drafts. Test issue reconciliation with a fake tracker using [check 4](#task-results-and-follow-up-acceptance) before connecting a repository.
- [x] Add **Projects → Memory** to inspect sources and correct or forget notes per project. Keep memory private even when Git task history is enabled.
- [x] Add search and retention settings to Project Memory. Never delete a note without the user.
- [x] Implement Git-backed coordinator configuration and verify that fetching updates never exports local project data.
- [ ] Complete custom agent profile and worker management, including dependency checks on removal.
- [x] Add per-project specialization management in **Workers & Capabilities**. Support custom child roles, inherited instruction previews, project defaults and validation of parent changes.
- [ ] Add the [worker hierarchy](#worker-hierarchy) and manual branch editing first. Verify navigation and inheritance offline.
- [ ] Add [Enhance with prompt](#enhance-with-prompt) with editable proposals, impact previews and review before saving. Run the [worker hierarchy checks](#worker-hierarchy-acceptance) with a simulated provider.
- [ ] Add [worker revision history](#worker-revision-history) to the same editor. Verify that an earlier version can be reviewed and restored after the parent changes.
- [ ] Add **By worker** and **Since your last visit** to the [Dashboard](#dashboard), then [find and compare runs](#find-and-compare-runs) from local records. Run the [desktop workflow checks](#desktop-workflow-acceptance).
- [x] Save game target platforms per project and include them in the worker preview independently of the selected engine.
- [x] Save opt-in task summaries to a local folder and reject the coordinator's checkouts.
- [x] Commit task summaries locally with per-project consent and checks that exclude the coordinator and project repositories.
- [ ] Push committed history with separate explicit approval.
- [ ] Complete compact management views and failure handling.

### Phase 5 — Sounds and status icon

This phase depends on no later work and can run on the mock at any time.

- [ ] Use the monochrome mascot in the macOS menu bar for both flavors. Check it in light and dark menu bars, on a selected item and on Retina and standard displays.
- [ ] Create the sound set for approval, input, failure, finish and interruption. Confirm that people can tell them apart without looking.
- [x] Play sounds from runtime events with the priority, grouping and minimum gap above. Test the selection logic without an audio device.
- [x] Add **Settings → Sounds**, **Preview** and **Mute sounds**. Keep the choices across restarts and separate for dev and prod.
- [ ] Verify playback, volume, a missing audio device and Do Not Disturb on each native desktop.
- [ ] Add a monochrome status icon that follows light and dark panels on Windows and Linux.

### Phase 6 — UX polish

Polish the desktop UI once the features in Phases 1–5 have settled, so each form is tidied once. Until then, fix only UX problems that block use. Keep behavior unchanged while refining the layout and controls.

- [ ] List every form and dialog, including New Task, Edit assignments, Projects, Workers, Agents, Memory, Settings and request replies. Note where each one departs from **Form controls**.
- [ ] Move them all to one shared form layout with the same labels, spacing, field widths, errors and button placement.
- [ ] Stop controls and text from shifting when a value changes, as described in [Form controls](#form-controls). Fix it in the shared controls where possible. Start with the toggles whose label width changes between **On** and **Off**: **Worker enabled**, **Release decision**, **Commit summaries**, **Save answers to Project Memory** and **Settings → Sounds**. The **Worker enabled** row also swaps the hint beside the switch, which moves **Customize** and **Add specialization**. Then cover **Required** and **Optional** in the interview, the ✓ and + marks when choosing who receives an update, the volume percentage, buttons that switch between **Show** and **Hide**, and the connection status in the page header.
- [ ] Check project, agent and worker selectors in Projects, Workers and New Task for keyboard navigation, readable availability labels and consistent empty states at minimum width.
- [ ] Run the [guided workflow checks](#guided-workflow-acceptance) with first-time users, vibe coders, developers and team leads. Record where they need help or misunderstand an action. Repeat [project search checks](#project-search-acceptance) with both palettes and large text.
- [ ] Rearrange screens that feel unfamiliar to follow Togok, Gitok and common desktop conventions.
- [ ] Add scrolling and a drag handle for height to every long text field, starting with the task prompt. These fields currently open at a fixed three rows.
- [ ] Add [Markdown viewing and editing](#markdown-viewing-and-editing) across the desktop UI. Reuse the same renderer for read-only content and draft previews.
- [ ] Check every form at the minimum window size, in both palettes and with the keyboard only.

### Phase 7 — Remote access and mobile web dashboard

**Low priority.** Defer [remote access](#remote-access-from-a-phone) and the [mobile web dashboard](#mobile-web-dashboard) until after Phase 6. Remote features and their acceptance tests do not block desktop releases or coordinator work.

- [ ] First deliver pairing, revocation and a read-only web dashboard for active tasks. Test from a phone on the same network and over a private VPN with the desktop UI closed.
- [ ] Add control and approval permissions separately. Run the [remote access tests](#remote-access-acceptance) with the mock before exposing each verified adapter action. Then test optional alerts with a locked phone.

### Later candidates

- P1: desktop notifications, usage monitoring and user-initiated retry where supported.
- P2: personal task templates and scheduling. Shared workflow presets are part of the P0 coordinator work.

## 8. Acceptance criteria

- Confirm a project decision in one session, restart Mandoor and open a related task with another agent. Verify the decision and its source appear without repeating the question or scanning the entire repository. Change a referenced file and verify the affected entry is rechecked.
- Start with a clear brief and verify no interview appears. Leave one acceptance criterion ambiguous and verify only that gap is raised. Confirm the answer and verify the next related task uses it. A correction replaces the old answer and a forgotten entry stays out of future briefs.
- Switch between two projects using the same coordinator. Verify recalled context never crosses projects, appears in the coordinator or enters exported history. Exclude an entry before launch and verify the agent receives none of its recalled text.

- Have agent A commit one step, record a decision and reach its quota before the next step. Switch to agent B. Verify B receives the approved context, finds the same revision and continues the same item without asking for the brief again or duplicating the commit. Reject stale replies from A and request fresh approval for any pending gated action. Both attempts remain visible in order.
- Restart midway through a handoff. Verify one owner, preserved local edits and no duplicate run. A stale checkpoint, unconfirmed write or incompatible destination blocks continuation and explains why. Verify that no private project data reaches the coordinator repository.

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
- Open the timeline of that task. It shows when each item was delegated, to whom, why C and D waited and what let them start. In **By time**, overlapping bars match the workers that ran together.
- Let a worker start, wait for input, resume and finish. Verify one green segment in **By phase** and two in **By time**. Both views show the same durations. The completed worker's times stay fixed while another worker continues.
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
- In a project with a Go API and Flutter app, enable both specializations. Verify that the API item suggests **Developer → Backend Developer → Go Developer** and the app item suggests **Developer → Mobile Developer → Flutter Developer**. Check the evidence for each suggestion. An ambiguous manifest keeps the project default. An explicit choice of Developer takes precedence.
- With `game/project.godot` and `api/go.mod`, verify that only the game item suggests Godot Developer. Select Android and Windows, reopen the project and confirm both targets appear in one Godot assignment. No supporting worker starts automatically. Disable Godot Developer and verify the project default remains available.
- Assign Flutter Developer and verify that a single instance uses one slot and receives each role's instructions along the selected path exactly once. Exclude Backend instructions. Edit the parent instructions and hand off the running item. Only a new run receives the edit. Verify that the child cannot widen permissions.
- Reject a missing parent or a cycle with the affected role path. Verify a project with only Developer still runs and a local specialization never appears in another project or the coordinator checkout.
- Customize Tester and add a local role in Web. After reopening the app, verify that API and the coordinator files are unchanged, Web task creation shows the local role, and resetting Tester restores inheritance without deleting local roles.
- Verify that two projects can use the same local role name without sharing settings or merging graph nodes. Mock sessions receive only their own effective context. Disabled roles cannot start new tasks, and editing a role does not alter an active session.
- Restrict an operation in Web and try to enable it in a task override. The effective preview and runtime both enforce the restriction. A backend unable to enforce it fails preflight with a clear reason.
- The UI follows verified Togok/Gitok conventions and remains compact.
- Open every form in turn. Labels, spacing, errors and buttons sit in the same places and look the same.
- At the minimum window size, with normal and large text, switch every toggle on and off with the mouse and the keyboard. Compare the bounds before and after. The label, the control and everything beside it keep the same position and size, and no line wraps differently. Include **Worker enabled** for a default and a non-default worker, a volume change from 100% to 80% and the page header while it changes from **Runtime connected** to **Saving…** and back.
- Paste a 200-line task into New Task at the minimum window size. The prompt scrolls to its first and last line, its height can be dragged larger and smaller, and the primary action stays reachable. Resizing keeps the text, cursor and attachments. Repeat with another long text field.
- Open a saved worker instruction containing `# Setup`, `**Required**`, a table and a fenced code block. **View** displays a heading, bold text, table cells and literal code without the surrounding Markdown markers. Edit a line, preview the unsaved change and return to **Edit** using the keyboard. Verify the source, selection and cursor survive, the saved version stays unchanged and a read-only agent answer offers no **Edit** action. Repeat in light and dark themes.
- Launch dev and prod in both light and dark system modes. With a form draft open, switch the system appearance in both directions. Verify that all open windows update without a restart, the draft and selection survive, and Dashboard labels and status badges remain readable.

### Guided workflow acceptance

1. **First project.** Start with an idea for a small shop, no repository and no configured CLI. Reach a draft without terminal commands. Verify that setup preserves the idea and the user can explain what a simulation will do. Declining setup starts no download or live request.
2. **One draft.** Answer an offline-sales question once. Inspect the suggested team, open Advanced, change an assignment and collapse it. Keep the answer, override, required checks and permissions. A developer can still select a custom coordinator and inspect dependencies.
3. **Informed decisions.** Before approval, identify which files could change, who receives data and what spending is unknown. Decline the request. Close and reopen the window while another worker continues. Identify what finished, what is waiting and how to stop it. A failed worker offers a recovery action without replaying completed work.
4. **Try and revise.** Open a sample app preview and request a change to one button with an annotation. Verify the revision, target and unchanged login requirement in the draft. Reject a stale selection. Repeat with a CSV comparison and an unavailable emulator. No preview action publishes anything.
5. **Return and recover.** Reopen a project with unsaved edits, compare two named versions and cancel a restore. Verify no change. Confirm a supported restore and verify the prior state remains recoverable. Explain which data and external actions remain unchanged. Inspect a proposed release destination without deploying.

### Project search acceptance

1. Register 50 projects, including two with the same name in different folders. In Ask, Plan and Task, search by a mixed-case name or path and select the intended ID by keyboard. The closed field occupies one row at minimum width. A long list scrolls inside the popup.
2. Type a query with no matches, clear it, move focus and press Escape. The project, manual assignments, draft and launch review stay unchanged. Selecting the same ID also leaves them intact.
3. Switch projects with a draft, attachments and an `@` reference. Cancel first and keep the draft untouched. Confirm the switch and verify the destination folder and its permissions. The earlier project's recalled notes and approvals no longer apply. Require review of the retained inputs. A same-named file in the new root cannot silently replace an approved reference. No worker starts.

### Desktop workflow acceptance

Use Togok's pattern of inspecting first, reviewing the exact selection and finding the result again. Test with synthetic projects and no live provider.

1. **Check a project.** Inspect a Flutter app and Go API. Verify both working directories. Make a manifest unreadable and check again. Show incomplete coverage, keep the saved setup and execute no project command.
2. **Fix a blocker.** Filter a three-worker draft down to one row. The summary still counts three assignments and exposes a hidden blocker. Fix it, return and review only what changed in context. Clear all assignments and confirm that launch is disabled.
3. **Revisit a prompt edit.** Save two Flutter Developer revisions, then tighten the parent's write policy. Preview the first revision, cancel, reopen it and save. Verify a third revision, the current restriction and an unchanged running worker.
4. **Return after time away.** Close the UI with an open approval. Complete a check and retry another worker. Reopen twice, switch grouping and mark the summary as seen. Each event appears once, the approval stays pending and a later event stays unread.
5. **Trace the result.** Search for the failed attempt after a retry. Open its original event and return to the same filtered row. Compare two runs, then change the base revision or remove usage data. Explain which comparisons are unavailable and why.

### Project setup acceptance

1. **Choose an agent.** Use fixtures for an installed agent, two profiles sharing one adapter, a preview-only adapter and a missing executable. Select a profile by keyboard, reopen the project and verify its ID, model and account. Remove the executable and refresh. Keep the selection visible, block unsupported launches and send no prompt.
2. **Clean a CSV.** Register a project with a synthetic CSV and choose only Data Engineer for a plan. Verify that enabling a role starts nothing. Set it as the default and open a draft. Only that role is prefilled. Request a transformation needing independent verification and confirm the missing check is flagged before launch.
3. **Keep user choices.** Disable a default role, reload a coordinator with a new role and reopen the project. Both roles stay off and neither appears in the draft. Verify that upgrading a pre-existing project preserves its choices and running workers.

### Worker hierarchy acceptance

1. Search for Flutter in the starter catalog. Reach **Developer → Mobile Developer → Flutter Developer** using the keyboard. Distinguish a similarly named local role. Disable Mobile Developer and verify that Flutter Developer remains selectable and inherits its parent's restrictions.
2. Move a local branch and inspect the changed instructions on a descendant. Reject a missing parent, a cycle and a move that puts any descendant at level nine. A rejected move leaves the saved tree unchanged.
3. Use the Riverpod example with a simulated provider. Verify the outgoing preview, refine the draft and discard it without changing the project. Try again and save a child. Reopen the project and confirm that only the child adds the new checks, each inherited rule appears once and the coordinator and other projects are unchanged.
4. Change a parent after review and require a fresh preview. Reject a proposed permission increase. Verify that a running worker and its handoff keep the original instructions while a new run receives the saved change.

### Coordinator acceptance

Use synthetic projects and the mock adapter. Run cases 1–3 for P0, 4–5 for P1 and 6 for P2. Keep plan simulation separate from the execution test.

1. **Validate.** Load the original 12-role coordinator and a custom one without presets. Validate every new preset and its role, skill, template, policy and checklist references. Reject a missing parent, duplicate skill, dependency cycle and an escaping path with the file and item identified. A failed update keeps the last valid selection.
2. **Simulate.** Request “Add login to a Flutter app with a Go backend.” Expect assignments for Product Analyst to define success and failure cases, Architect to identify the modules and API Designer to specify the contract. After the contract, Flutter Developer, Go Developer and test design can run together. Preview integration followed by independent Flutter review, Go review and integration tests on the combined revision, then final verification and the user's release decision if requested. Confirm the preview creates no session or worktree and makes no provider call.
3. **Execute on the mock.** Limit the project to two slots and verify dependency order, capacity and distinct authors and reviewers. Reject self-approval and stale evidence after a contract change. A one-file fix should avoid the full feature team. A Research run should leave the checkout unchanged.
4. **Check context.** Compare a Flutter module using Riverpod, a Dart-only package and a Go API. Verify each suggestion cites the correct file, each skill appears once and unrelated context stays out. Change a manifest or skill after review and require a new review. Exceed one worker's budget and verify required constraints survive summarization.
5. **Check coordination.** Restart with a pending `QUESTION` and a delivered `CONTRACT`. Reject duplicate and misdirected replies. Escalate a blocker without halting unrelated items. Test all five autonomy levels against a denied write, an approval request and an exhausted correction budget.
6. **Measure.** Count a retry and a handoff once per attempt. Hide pricing for one model and verify missing cost is visible, never treated as zero. Compare quality and token use for the same brief with and without duplicate context.

### Token efficiency acceptance

1. **Preview locally.** Review a direct Ask and a Flutter and Go Task. Reopen both previews without a provider call. Count a shared contract in each recipient's request, deduplicate repeated references within one request and flag any unmeasured attachments. With no model counter, show bytes and unknown tokens.
2. **Preserve coverage.** Narrow the Task to a Flutter-only fix. Remove unnecessary API work from the suggestion and retain independent review and testing. In a fresh handoff, confirm the worker gets the verified checkpoint and required evidence without earlier chat or unrelated logs. A changed contract invalidates the previous review.
3. **Share a budget.** Give two ready workers a combined allowance of 1,000 tokens. Each needs a reservation of 600. Admit only one. Restart, then deliver its 350-token usage report twice. The second worker can now start once. Repeat with an absent report and confirm it never counts as zero.
4. **Verify savings.** Compare full and scoped requests for the same brief, model, revision and checks. Include planning, tool results, retries and handoffs in the reported totals. Require equivalent verified outcomes. Report mock reductions as estimates and withhold a savings percentage when actual usage is incomplete.

### Remote access acceptance

- Pair a phone for one dev project. Refuse an expired or reused code. Verify the phone cannot see another project or the prod runtime. With the desktop window closed, follow a mock task, receive a generic alert and open its pending request. **View only** cannot issue commands even if a client submits one directly.
- Grant **Control**. Send a correction to one worker, pause and resume it, then confirm a kill. Verify the desktop and phone show the same recipients, checkpoints and outcome. Confirm **Control** alone cannot approve a request.
- Grant **Approvals**. Answer the same request on both devices, drop one response and restart the runtime. Verify one recorded decision and no automatic resend. Change the requested action after preview and verify the old approval is refused.
- Disconnect the phone, put the host to sleep and reconnect after wake. Verify stale state is labeled, offline taps cause no changes and the latest snapshot replaces the old one. Revoke the phone during an active session and verify reads, commands and alerts stop while local execution continues.

### Internationalization acceptance

- Launch both flavors with a non-English system language. Verify the bundled UI and accessible names use US English offline. Switch the system clock between 12 and 24 hours and check the timeline.
- Render `preflight.ready_count` with 0, 1 and 2. Expect **0 workers can start now**, **1 worker can start now** and **2 workers can start now**. A missing key or renamed argument must fail validation before packaging.
- Change the **Need Input** label in a test catalog. Verify request routing and preflight still work, saved outcomes keep their original values and an older journal opens unchanged. Verify a user-supplied project name containing braces and non-English characters appears exactly as entered.

### Proposed Prepare workflow acceptance

Use a disposable mock project with two slots. Request “Export filtered orders as CSV.”

1. Mark the choice between the current page and all matching orders as required. **Plan** can describe both options. **Task** shows **Need Input**. Choose all matches and verify the question is resolved. Removing the check for that criterion blocks launch until a check is assigned.
2. Agree on the export endpoint and filter parameters in the brief. Assign the API and download button to separate writers. Change the filter parameters after review and verify the old launch is refused. Review again and start once. Both writers run together, then independent review and testing run against the same combined commit.
3. Give the tester a fixture with 25 matching orders across two pages and 3 excluded orders. Simulate the API returning only the first 20. Verify the report links the missing five to the API item. Return it for correction and restart the runtime. Only one correction starts and the button implementation stays intact.
4. Reject passing evidence from the old commit. Verify that the new CSV contains exactly the 25 matching order IDs, each once. Only after all required checks pass on the revised commit can the task succeed. Nothing is published.

In a separate run, have the API worker report that it needs a new query helper. Verify the button work continues, the proposed helper cannot start without review and a proposal that makes the helper wait for the API is rejected as a cycle.

### Prepare resilience acceptance

Use the CSV task with a Flutter client, a Go API and two worker slots. Use synthetic inputs and the mock runtime. Keep rehearsal separate from execution.

1. **Resolve one decision.** Supply a conflicting project note about pagination. Answer once for the client, API and tests. Leave the note intact. Remove the only producer of the export contract and verify that the plan identifies its consumers. Restore the producer. The plan can start, but consumers wait until the contract passes its check.
2. **Rehearse a failure.** Remove the independent verifier and simulate a single slot. Show the missing verification and the work that can proceed sequentially. Discard the experiment. Confirm the original draft, capacity and attempt allowance are unchanged and no session or worktree exists.
3. **Change a contract.** After the client passes a check against version 1, replace the pagination contract with version 2 through **Replan**. Keep the commit unchanged. Invalidate the client result and its dependent export check. Preserve an unrelated formatting check. Restart and deliver a late version 1 pass. Only evidence against version 2 can clear the affected checks.
4. **Share a resource.** Give two tasks the same emulator. Admit one device test and let an unrelated API check use the other slot. Restart with the first owner unconfirmed. The second test waits until release is confirmed, then starts once.
5. **Respect the limit.** With one attempt left, make two items eligible together. Admit only one. Restart and request a retry or handoff. Neither starts without an approved increase. The task cannot pass with a missing check.
6. **Recover a draft.** Save with a required decision open. Reopen after a manifest changes and require review. Resolve the decision, then drop the launch reply and restart. Recover one task and one set of assignments. A new run requires a separate review.

### Task results and follow-up acceptance

Use the CSV example above, disposable worktrees and a fake tracker. No live provider or external issue is needed.

1. **Review the result.** Finish all workers with one required check reported only by its owner. Show the gap. Repeat with a pass on an older commit. A new valid check clears the gap without approving a release. Move the user's branch and verify the displayed diff still uses the recorded commits.
2. **Compare a failure.** Fail the export check on the candidate only, then on both revisions with the same error. Remove the check from the base and expect **Inconclusive**. The required check remains failed in all three cases. Leave the user's files and index untouched.
3. **Stop repetition.** Allow three automatic corrections. Simulate two identical failures without changing the inputs. Verify no further automatic attempt starts after restart or handoff. A separate item continues. Review a changed input and resume with the remaining budget. A reviewer rejection never enters this loop.
4. **Keep a discovery.** Two workers report the same unrelated bug. Reconcile both observations with one closed issue. Simulate a lost submission receipt on a different bug and restart. Confirm one issue and one linked draft after repeated clicks. With tracker access disabled, retain an optimization locally. Confirm that security details appear in neither the list nor the tracker.

### Live Task Steering acceptance

1. Run two Developer instances and queue a Tester. With no question open, send “Reuse the existing token parser” and `@src/auth.rs` to the API developer only. Verify the UI developer and Tester receive neither. Change the file between review and send and verify the stale update is refused.
2. Send a second update to **All Workers**. Verify the Tester receives it before starting. Restart after one worker acknowledges and another loses its receipt. Show both outcomes in the timeline without duplicate delivery. A replacement session cannot acknowledge the old update.
3. Pause a writer whose adapter lacks live input. Use **Steer** to replace an instruction and **Resume** in a fresh, reviewed session. Verify the next unfinished step uses the correction, with one writer, no repeated commit and no inherited approval. Repeat with an unconfirmed stop and verify no new session starts.
4. Ask **Coordinator** to change an API contract. Verify the plan identifies dependent checks, an unrelated item continues, and no change reaches workers before review. Kill a targeted worker while an update is queued. Verify no late delivery, automatic restart or private text in exported history.

### Claude Code and Hermes Agent acceptance

- Run the same disposable project through **Ask** and **Plan** on each adapter. Verify the selected agent and model, reviewed context, read-only access and cancellation. Force-close the UI and reconnect without duplicating work.
- Once both adapters support **Task**, repeat the handoff test in both directions. Verify the receiving agent can identify the last confirmed step, explain the outstanding blocker and continue from the same revision without repeating completed work.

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
- Kill a task with one worker running, one queued, one waiting for approval and one merging. Nothing new starts, the approval never runs, no partial merge remains and every process of the task ends. Another task in the same project keeps running.
- Kill a fixture worker that ignores a polite stop and has started its own child processes. All of them end before the worker shows **Killed**. Repeat with a stop that cannot be confirmed. It shows **Kill not confirmed**, keeps its slot and never claims success.
- Stop the runtime right after a kill is saved. After a restart, the kill continues and the agent does not resume. Output that arrives late changes neither the result nor the combined branch.
- Kill a worker that changed the wrong files. The user's checkout and branch stay unchanged and its changes remain readable. **Restart with corrections** starts from the last good revision, includes the correction and contains nothing from the killed conversation. The timeline shows who killed it, when and the reason if one was given.
- Let a fixture worker write outside its scope. **May be off track** appears with the file name while it still runs, and the worker continues until the user decides.

## 9. Open decisions

- Can a dedicated Hermes gateway provide a verified, fully loaded empty inventory before submission and a definitive stop receipt afterwards?
- How to coordinate tasks that span multiple repositories, including Git submodules. Modules in one repository use ordinary worktrees.
- Whether each CLI can commit inside a linked worktree under its sandbox. If not, the runtime commits the worker's reviewed changes.
- How a worker prepares dependencies in a new worktree without an expensive full install, and which build caches are safe to share.
- Whether global and project worker limits need to account for CPU, memory and provider rate limits.
- Minimum supported OS versions and distribution channels.
- Which model discovery mechanisms each adapter supports and which integrations follow Claude Code and Hermes Agent.
- How to version coordinator resources and migrate manifests as the skill and workflow catalogs grow.
- How to provision trusted HTTPS for the private dashboard and which mobile browsers support alerts when closed. Evaluate an optional relay separately if private network access proves impractical.
- Whether account switching stays manual or may follow a user-defined order, how each CLI isolates sign-ins, and what each provider's terms allow for multiple accounts.
- Whether `@` should offer files ignored by Git, and how adapters without image support should handle images.
- Journal compaction and background process supervision for external agents.
- Default concurrency limits and timeouts.
- Git authentication, synchronization policy, conflict handling, and history format.
- Permissions and approval policy.

## 10. Specification maintenance

- Agents must read [CHECKPOINT.md](CHECKPOINT.md) before resuming development. Keep progress, verification results, blockers and next steps there. Update **Resume here** in place so the next agent has a single starting point.
- Agents must record every changelog entry in [CHANGELOGS.md](CHANGELOGS.md) only. For each revision of this specification, add one entry at the top of the list and update the version and date in the header of NEXT.md to match.
- NEXT.md is the evolving source of planned product requirements and implementation direction.
- Add new requirements as they are agreed; update affected sections and acceptance criteria.
- Keep proposed decisions distinguishable from confirmed requirements.
- Mark checklist items complete only after implementation and verification.
- When a user-facing feature is complete, update [README.md](README.md) in the same change. Explain how to use it and distinguish simulations, previews and verified live behavior.
- For major UI changes, add or refresh screenshots from the running build in `docs/screenshots/`. Use a disposable project with synthetic data. Check each image for private details and readable controls, add descriptive alt text and verify the relative links in the rendered README. Keep planned features in NEXT.md until they ship.
- Do not implement speculative future features solely because they appear as open decisions.
