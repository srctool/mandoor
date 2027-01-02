# Mandoor specification changelog

This file tracks revisions of [NEXT.md](NEXT.md), newest first.

- 2027-01-02 — v0.173 finishes the Results step of Phase 3. Two new checks show that a paused correction cannot be handed off and that a reviewer's rejection never starts a correction by itself.
- 2027-01-02 — v0.172 marks the Phase 3 steps for Kill and restart and for the Prepare checks as done. Every part has a mock test.
- 2027-01-02 — v0.171 marks the opt-in rules for project history as done after checking them against the existing test.
- 2027-01-02 — v0.170 completes Compare runs. It names a changed workflow and links open checks, corrections and the longest waits to the attempts behind them.
- 2027-01-02 — v0.169 groups Worker Performance by workflow too. A task remembers the preset its plan started from, even if you edited the plan. Older tasks show none.
- 2027-01-02 — v0.168 plans stable positions for controls. A label, a toggle and the items beside it must stay in place when a value changes. Phase 6 lists the controls that shift today.
- 2027-01-02 — v0.167 previews what a changed worker role does before you apply it: the old and new path, rules it gains or loses, its write access and the roles below it.
- 2027-01-02 — v0.166 explains in the Result card how to try, keep and undo a result. Each Git command can be copied. Mandoor never merges or publishes by itself.
- 2027-01-02 — v0.165 adds a Result card to ended tasks. It names what was verified, what was not, the exact revision, whether your files changed and a command that opens the result.
- 2027-01-02 — v0.164 accepts planned inputs in workflow files and in proposed plans. A workflow is refused if no earlier item may write.
- 2027-01-02 — v0.163 lets each project choose its workers. New projects start with none and suggest a few with a reason. Workers added to the coordinator later stay off.
- 2027-01-02 — v0.162 marks 27 more requirements as done after checking them against the existing tests. They cover scheduling, corrections, handoffs, persistent sessions and recovery.
- 2027-01-02 — v0.161 shows who moves each expected result now. Task Details counts only results verified by another worker and names the one that needs you.
- 2027-01-02 — v0.160 shows what each approval means: its purpose, target, expected effect, whether it can be undone and what happens if you reject. Missing statements are named as missing.
- 2027-01-02 — v0.159 marks four requirements as done that earlier versions already met: project list, multiple agents, a saved kill and a confirmed kill.
- 2027-01-02 — v0.158 adds Before you start to the review. It names the result, the files, what leaves this computer, the known usage, your decisions and how to stop.
- 2027-01-02 — v0.157 adds Which action fits? to the task details. It groups the available actions by intent, with their effect, the workers they reach and the cause of a problem.
- 2027-01-02 — v0.156 lists the actions you approved before a kill and in the killed work, because a kill cannot undo them.
- 2027-01-02 — v0.155 shows the inherited rules next to two role versions and names the coordinator rules that changed since a save.
- 2027-01-02 — v0.154 adds autonomy level 4. Work that fails the project check runs again within the attempt limit. Two equal failures in a row pause the next attempt in Need Input.
- 2027-01-02 — v0.153 adds autonomy levels 0 to 3. A project sets the limit and a task can choose a lower level. An assisted task waits for your approval before each start.
- 2027-01-02 — v0.152 adds planned inputs to the Task editor. An item can name a file that earlier work creates, needs a producer with that path in its write scope and waits if the combined result lacks the file.
- 2027-01-02 — v0.151 lists reported input, cached input and output tokens by attempt in the session review, names attempts without a report and states that the cost is unknown.
- 2027-01-02 — v0.150 offers a draft note for Project Memory when a task ends. It names the recorded results, waits for the user's confirmation and keeps the combined commit of the task.
- 2027-01-02 — v0.149 sums up ended work by role, agent, model and mode on a Worker Performance page. First checks, final results, failures, waiting time and missing token reports stay apart.
- 2027-01-02 — v0.148 opens one timeline event by its ID from All Tasks. The page scrolls to the expanded row with the keyboard focus on its link.
- 2027-01-02 — v0.147 compares two ended runs of a project from saved records. Changed inputs come first, and differences in time and tokens appear only if the brief, base, checks and mode match.
- 2027-01-02 — v0.146 lists the earlier versions of a role in a project from its saved settings, compares one with the editor by line and by resolved settings, and restores it as a draft that the user still has to save.
- 2027-01-02 — v0.145 adds a local search in All Tasks by project, brief, role, ID or commit that names the matching attempts, and shows the tokens that replaced attempts used.
- 2027-01-02 — v0.144 keeps private follow-ups per project. The user saves an out-of-scope finding with its task, attempt and commit, adds further sources to the same item and opens one reusable draft task from it.
- 2027-01-02 — v0.143 moves the keyboard focus and the scroll position to a field without waiting for a window frame, so a fix link also works while the window is covered or hidden.
- 2027-01-02 — v0.142 adds Compare with base for a check that failed after a merge. One reviewed run of the same command on the recorded base tells a new failure from an old one, survives a runtime restart, can be stopped and never waives the check.
- 2027-01-02 — v0.141 shows the size of every request before a start and lets simulated workers share an optional token budget. Reservations, reports and raises survive a restart, and missing reports are never counted as zero.
- 2027-01-02 — v0.140 asks once when the instructions of an assignment contradict the brief or a saved decision, shows whose instructions each option changes and allows an explicit exception.
- 2027-01-02 — v0.139 explains why each assignment is needed and proposes a smaller team. It can remove work that no result needs, combine related edits with the same settings or keep one worker for an Ask. Independent checks and explicit choices stay.
- 2027-01-02 — v0.138 adds local English and Indonesian mode hints, distinguishes simulation, live Codex and local previews, and explains the effects of closing the window before launch.
- 2027-01-02 — v0.137 binds a reviewed launch to the exact Project Memory entries and their linked file versions. A relink now invalidates approval even when the rendered note text stays the same.
- 2027-01-02 — v0.136 adds an on-demand comparison of the recorded base and combined Git commits, with exact file attribution when possible and a separate group for uncertain changes. Module suggestions also identify competing manifests in the same directory.
- 2027-01-02 — v0.135 adds optional project checks with local manifest evidence, module-specific copyable commands, enabled worker suggestions and comparisons against the last complete check in this window.
- 2027-01-02 — v0.134 extends YAML role requirements, workflow module selection and launch validation to named Cargo and Node.js packages. Declared dependencies can select skills without installing packages or invoking scripts.
- 2027-01-02 — v0.133 adds a read-only session summary to Task Details and puts missing or outdated result checks first. A pending release stays separate from unfinished work.
- 2027-01-02 — v0.132 shows where each item’s resolved instructions came from, including repeated files, unchanged workflow skills and recalled notes. The source list uses the same reads as the size limit.
- 2027-01-02 — v0.131 links blocked workers to the affected assignment, role, agent, model, account, instructions, scope, resources or mock scenario. A settings visit preserves the editor and rechecking remains a preview. Capacity now uses the same first group as rehearsal.
- 2027-01-02 — v0.130 discards late review reports before they can populate another draft with recalled notes, required questions or launch checks. A task that already started keeps its receipt.
- 2027-01-02 — v0.129 opens required answers, missing checks and project settings from a blocked Task and restores the editor on return. Project Memory flags conflicting recalled fields and explicitly opposite instructions.
- 2027-01-02 — v0.128 keeps each independent check tied to its current producer across contract revisions. Replan can preserve an unmerged mock edit, expire its consent and request a fresh worker. Old findings and merge results cannot authorize the replacement.
- 2027-01-02 — v0.127 shows task capacity, checked results and blockers throughout review. Search preserves every assignment. Check again compares the reviewed inputs. The editor can order writers with overlapping scopes and keep required decisions attached to their questions.
- 2027-01-02 — v0.126 saves private YAML draft versions and links each reviewed version to one task. Reopening checks for changed inputs. An IPC test drops the launch reply and recovers the same task after restart.
- 2027-01-02 — v0.125 reserves named test resources across mock tasks at dispatch. Interrupted owners retain their resources through recovery. Rehearsal shows conflicts without taking a slot.
- 2027-01-02 — v0.124 verifies a blocked Git handoff after restart. Replan now warns when the remaining allowance cannot cover queued items. Task review lists the recipients of each named output.
- 2027-01-02 — v0.123 adds an optional task attempt limit, one-at-a-time approvals and failed prerequisite trials. Dispatch, retries, restart and review use the same journaled count.
- 2027-01-02 — v0.122 adds named outputs to Task and workflow YAML. Consumers wait for a passed check. Replan preserves unrelated work and queued recipients, and refuses to interrupt an active recipient. IPC 6 and journal 7 carry the change.
- 2027-01-02 — v0.121 checks automatic remote control and background activity in Claude fixtures. An offline Hermes probe now inspects an isolated managed worker before the turn and tests recovery after an abrupt process exit.
- 2027-01-02 — v0.120 plans guided and advanced controls on one draft, result previews, visual revisions, version recovery and a searchable project selector with a 50-project acceptance scenario.
- 2027-01-02 — v0.119 rehearses manual and edited drafts with a capacity snapshot and an unavailable worker. Matching brief and memory fields with different values raise a single shared question.
- 2027-01-02 — v0.118 plans searchable agent selection based on local availability and a small, user-selected set of workers for each new project.
- 2027-01-02 — v0.117 plans local token estimates, smaller worker teams, scoped context, concise handoffs and shared task budgets across Phases 2–4.
- 2027-01-02 — v0.116 offers explicit Flutter and Go module choices in workflow previews and the CLI. The worker context budget now counts memory and criteria and includes repeated file references once.
- 2027-01-02 — v0.115 adds reviewed replacement of a checked mock result before release. Protocol 5 shows affected workers and results. A two-slot test rejects earlier attempts after restart even on the same Git commit.
- 2027-01-02 — v0.114 binds simulated checks to their starting revision, blocks release on stale independent results and lets the user repeat a read-only check on the current Git candidate.
- 2027-01-02 — v0.113 proposes decision and coverage checks, rehearsal of edited plans, versioned shared inputs, resource scheduling, task attempt limits and recoverable drafts in [Prepare](NEXT.md#prepare-before-execution).
- 2027-01-02 — v0.112 tests Hermes scheduling and owner replacement offline. An unknown claim keeps its slot and a stale owner cannot settle it.
- 2027-01-02 — v0.111 schedules rendered Markdown in View and source editing in Edit for Phase 6.
- 2027-01-02 — v0.110 moves the development status, verification notes and next steps to [CHECKPOINT.md](CHECKPOINT.md).
- 2027-01-02 — v0.109 checks Claude initialization, effective settings and MCP status without sending user input. Fixture trials reject partial replies, hooks, unexpected agents and model or permission changes.
- 2027-01-02 — v0.108 moves the specification history to CHANGELOGS.md and directs agents to record future entries here.
- 2027-01-02 — v0.107 proposes a task results summary, comparison of failed checks against the base revision, a pause for repeated corrections and private project follow-ups.
- 2027-01-02 — v0.106 proposes project checks, clearer task reviews, worker revisions, a desktop catch-up summary and searchable run comparisons based on Togok's workflow.
- 2027-01-02 — v0.105 adds ten editable workflow presets, module-aware Flutter and Go planning and nine shared skills. Protocol 4 carries the evidence needed to reject a stale plan.
- 2027-01-02 — v0.104 plans a searchable worker hierarchy and reviewed prompt edits for project roles and specializations in Phase 4.
- 2027-01-02 — v0.103 adds 24 roles to the local starter checkout, checks Flutter and Go module declarations for role suggestions and validates unselected coordinators offline.
- 2027-01-02 — v0.102 checks plugin discovery before signing in to the Claude fixture. Empty Claude Code 2.1.358 profiles reported six enabled plugins under sandboxed diagnostics.
- 2027-01-02 — v0.101 checks the installed Hermes WebSocket handler and turn runner offline and recovers lost receipts by principal, session and input ID.
- 2027-01-02 — v0.100 rejects linked attachment storage and prevents FIFO imports from blocking a worker. The Linux test bundle includes both flavors and three synthetic CLIs.
- 2027-01-02 — v0.99 checks the installed Hermes turn resolver before a prompt and verifies Linux process identity and recovery with cross-compiled fixtures.
- 2027-01-02 — v0.98 adds copied attachments to mock updates, checks queued delivery and rejects reused reviews. IPC protocol 3 and journal 6 preserve previous journals.
- 2027-01-02 — v0.97 shares project file completion between New Task, Add Context, Steer and Codex follow-ups.
- 2027-01-02 — v0.96 checks notification settings on Windows, GNOME and Plasma before playing a cue.
- 2027-01-02 — v0.95 recognizes a signed-out Claude profile, verifies offline macOS isolation and requires explicit empty trial inventories.
- 2027-01-02 — v0.94 compares a loaded Hermes agent with its session and verifies cancellation against an isolated admission ledger.
- 2027-01-02 — v0.93 keeps a waiting launch in the listener backlog, separates the response timeout and verifies the worktree test binary before restart.
- 2027-01-02 — v0.92 adds Windows and Linux sound playback and tray mute controls. Keyboard tests preview every cue and adjust volume.
- 2027-01-02 — v0.91 checks Claude sign-in in the same private directories as the trial and refuses workspace or permission drift.
- 2027-01-02 — v0.90 checks a disposable Hermes gateway, binds the profile path and rejects unloaded inventories after reconnect.
- 2027-01-02 — v0.89 adds a visual walkthrough to the README and makes documentation and screenshots part of feature completion.

- 2027-01-02 — v0.88 checks the installed Hermes policy builder and rejects incomplete or previously used sessions.
- 2027-01-02 — v0.87 clarifies both desktop warnings and tests their accessibility labels in both palettes.
- 2027-01-02 — v0.86 isolates Claude fixture directories and rejects residual changes.
- 2027-01-02 — v0.85 adds the offline Hermes gateway session and cancellation contract.
- 2027-01-02 — v0.84 keeps updates queued during worktree creation and fixes the interrupted merge and CRLF fixtures.
- 2027-01-02 — v0.83 links reviewed Codex follow-ups to completed answers. Protocol 2 and journal 5 preserve earlier journals.
- 2027-01-02 — v0.82 reports external input requests, approvals, tool use and file changes consistently. Recorded synthetic streams exercise all three decoders.

- 2027-01-02 — v0.81 defers remote access and the mobile web dashboard to Phase 7, after desktop UX polish.

- 2027-01-02 — v0.80 plans starter roles, skills, workflow presets and offline coordinator tests, followed by project analysis, worker communication, autonomy and cost reporting. It also adds a roadmap for monitoring and controlling tasks from a paired phone.

- 2027-01-02 — v0.79 lets the engine ask what an adapter can do instead of comparing its name.

- 2027-01-02 — v0.78 gives the runtime log times, a size limit and panics, and removes well-known key formats from it and from agent answers.

- 2027-01-02 — v0.77 saves each long worker context once in the journal (version 4) and fixes the Clippy failure on Linux and Windows.

- 2027-01-02 — v0.76 plans a shared message catalog from Phase 1, with US English (`en-US`) as the only language for now.

- 2027-01-02 — v0.75 keeps the runtime and reported results through a failed save, stops only the worker that fails, and versions the local protocol and the journal.

- 2027-01-01 — v0.74 says when a new attempt has not received earlier updates.

- 2027-01-01 — v0.73 adds an optional sound reminder for unanswered requests.

- 2027-01-01 — v0.72 adds **Mute sounds** to the status icon and plays sounds without a window.

- 2027-01-01 — v0.71 adds sounds on macOS with settings per event.

- 2027-01-01 — v0.70 edits results in **Replan** and keeps work apart when it never confirmed a correction.

- 2027-01-01 — v0.69 adds and removes waiting work in **Replan**.

- 2027-01-01 — v0.68 checks the worktree before paused work resumes.

- 2027-01-01 — v0.67 suggests who should receive an update, with the reason.

- 2027-01-01 — v0.66 adds **Replan** for work that has not started.

- 2027-01-01 — v0.65 lets a Plan propose results with an owner, a check and a reviewer.

- 2027-01-01 — v0.64 saves what reviewers find per result and returns rejected work to its owner for correction.

- 2027-01-01 — v0.63 adds results with an owner and a check to New Task, and holds the start for required decisions.

- 2027-01-01 — v0.62 adds reviewed updates, corrections, pause and resume for running mock workers.

- 2027-01-01 — v0.61 adds target platforms per project and shows them to every worker.

- 2027-01-01 — v0.60 adds worker specializations in the coordinator and per project, and suggests one from the files of a module.

- 2027-01-01 — v0.59 plans Live Task Steering with targeted context updates, pause and resume, reviewed plan changes and delivery tracking per worker.

- 2027-01-01 — v0.58 adds search to Project Memory and a setting for how long new prompts use a note.

- 2027-01-01 — v0.57 lists and deletes the changes of killed work after a confirmation, and warns when a running writer leaves its write scope.

- 2027-01-01 — v0.56 adds the optional reason after a kill and Restart with corrections on the mock, and lets a later runtime end a killed process that it can identify.

- 2027-01-01 — v0.55 adds Kill task and Kill worker with a confirmed stop, an undone merge and recovery after a restart. Tests used the mock and CLI fixtures.

- 2027-01-01 — v0.54 proposes Prepare in the existing Plan and Task flow, with explicit owners and checks for each outcome and a way to return failed work for correction.

- 2027-01-01 — v0.53 asks the Product Owner about marked gaps before Plan and Task, and lets a second simulated agent continue from the last verified commit.

- 2027-01-01 — v0.52 plans a final UX polish phase with one form layout, familiar placement, and scrolling and resizing for every long text field.

- 2027-01-01 — v0.51 adds Game Developer specializations, Godot recommendations, optional game roles and separate project target platforms to the roadmap.

- 2027-01-01 — v0.50 plans Kill task and Kill worker for agents that go off track, with a confirmed stop in Phase 2 and isolated changes and a corrected restart in Phase 3.

- 2027-01-01 — v0.49 plans optional worker specializations, per-item selection in Phase 3 and private project configuration in Phase 4.

- 2027-01-01 — v0.48 runs both priority adapters against fixtures in a test-only runtime, records why the Hermes `chat` command cannot be used live yet, and adds the first version of Project Memory.

- 2027-01-01 — v0.47 schedules Project Memory and a conditional Product Owner interview for Phase 2, with per-project memory management in Phase 4.

- 2027-01-01 — v0.46 adds cancellable checks and bounded stream decoding with supervised Ask and Plan fixtures for Claude Code and Hermes Agent.

- 2027-01-01 — v0.45 adds Claude Code and Hermes Agent CLI diagnostics, separate setup in YAML, model selection and local previews with no provider dispatch.

- 2027-01-01 — v0.44 binds simulated read-only checks to the combined Git commit and verifies new submissions, restart recovery and retry after outside edits.

- 2027-01-01 — v0.43 verifies the Git result again before approval, records the reviewed commit, links replacement attempts in both timeline filters and tests keyboard release decisions and simultaneous dev and prod package isolation.

- 2027-01-01 — v0.42 prioritizes Claude Code and Hermes Agent equally for Phase 2 integration and Phase 3 parallel execution and handoffs.

- 2027-01-01 — v0.41 adds dynamic handoff between agents to Phase 3, including checkpoint recovery, context review and ownership transfer.

- 2027-01-01 — v0.40 adds a default breakdown by phase, a chronological view and a separate elapsed timer to the task timeline.

- 2027-01-01 — v0.39 adds request-specific navigation, window-local answer drafts, recorded reply outcomes, separate approval confirmations, visible integration and release decisions, verified plan attribution, concurrent IPC handling and desktop coverage for retries and historical revisions.

- 2027-01-01 — v0.38 links timeline events to their original requests, workers and revisions, counts integration waits, keeps prompts and worker output out of new summaries, adds optional project deadlines for simulated requests and supports searchable model lists from coordinator YAML.

- 2027-01-01 — v0.37 records the first live read-only Codex Ask and Plan, adds local profiles and reviewed quota recovery, keeps merge checks running across runtime restarts and adds timeline navigation.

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
