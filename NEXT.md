# NEXT — Agent Coordinator

> Living specification · v0.81 · 2027-01-02
> Phase 1 desktop verification continues. Phase 2 has a read-only Codex preview and local Claude Code and Hermes Agent previews.

## Checkpoint

**Claude Code and Hermes Agent** — [Setup and local previews](README.md#claude-code-and-hermes-agent) use `claude` and `hermes` with built-in IDs or coordinator profiles. The optional `provider_clis` map lives in each flavor's `settings.yaml`. Help and version checks passed with installed Claude Code 2.1.358 and Hermes Agent 1.1.1 on both rebuilt macOS arm64 packages. The supervisor waits up to two seconds for helper processes to finish after the parent exits. Sign-in is a separate, explicit command. Only fixtures tested its positive, negative and ambiguous outcomes. Local Ask and Plan resolve the assignment and model without granting a launch token. Mixed mock workers stay idle. No live sign-in or prompt was requested for either CLI.

**Provider process checks** — Cancel a check in Settings or leave the page. Each command has a ten-second timeout. The fixture tests exercise [Claude events](https://code.claude.com/docs/en/agent-sdk/typescript) and Hermes JSONL with synthetic Ask and Plan inputs. They reject a model mismatch, partial output, unexpected tools, a late process failure and cancellation after the result. One provider can finish while its peer is blocked. Diagnostics use the same supervisor.

**Provider runs on fixtures** — The tests in `src/providers/trials.rs` start the unit test binary as a runtime, the only build that can send a prompt to either CLI. Installed builds keep local previews. A launch binds the executable, route, model and context from the review, and each one is checked again after the queue and before dispatch. Both fixtures ran Ask and Plan through new client connections, rejected streams, cancellation before and after delivery, and runtime loss before and after dispatch. Each prompt was sent once. No real CLI received a prompt.

**Hermes findings** — Read from the source of the installed Hermes Agent 1.1.1, not from a live run. `hermes chat` is a client of a separate gateway, and its own message says that accepted work continues there after the client ends. Stopping that process therefore proves nothing. Mandoor marks such a run **Interrupted**, holds the slot and says the gateway may still finish. An empty `--toolsets` value enables the default tools, no name selects zero tools, and the stream does not list the active tools. The prepared command passes an unknown name, which Hermes should refuse. Live Hermes runs need another route that can stop the work and prove that tools are off, such as its ACP adapter or the gateway's own interrupt call. For Claude Code, `--tools ""` means none, and its first event lists the tools for verification.

**Project Memory** — **Projects → Memory** holds notes the user saves: decisions, constraints, verified outcomes and open questions, each with an optional reason and related files. **Remember a decision** on a finished task links the note to it. Notes live in `memory/<project>.yaml` in the flavor's private data, never in the project, coordinator, journal or task history. A new prompt gets up to eight notes that share words or files with it. Matching is local and literal, so a note in other words can be missed. The review shows each note with its source, warns when a linked file has changed, and can leave out one note or all of them. The reviewed notes are part of each worker's context, so a later change to them or their files needs a new review. Tasks keep the copy they were given, even after **Forget**. Text with a well-known key format is refused, but this cannot find every secret. Removing a project deletes its notes. Mock Ask and Plan still start without a review. Mandoor does not write notes by itself or detect contradictions yet. The code is in `src/memory.rs`. The page searches notes, reasons and files for every word typed. Each project chooses how long new prompts use a note: always, 30, 90 or 365 days. Older notes stay listed and marked, and only a confirmed **Forget** deletes them. Correcting a note starts its period again.

**Product Owner interview** — Plan and Task reviews list questions only when the brief leaves something open: a line with `TBD`, `TBC` or `???`, a line after the first that ends with a question mark, or a related open question from Project Memory. A clear brief has no interview. A mock Plan with open questions waits for a review. Answers go into the brief as editable `Answer:` lines and the user reviews it again, or starts with questions open. **Save answers to Project Memory** is off by default. When on, the answers become decisions linked to the task once it starts, and each replaces the open question it settles. A saved decision settles the same question in later briefs until a linked file changes or the note is left out or forgotten. Mandoor reads these marks and does not judge the meaning of a brief, so an unmarked gap stays unnoticed. The code is in `src/interview.rs`.

**Checkpoint handoff on the mock** — A stopped, unfinished worker with its own worktree offers **Switch agent**. The review reads the checkpoint from Git: finished commits, changed files, uncommitted files, the next step and the source's last message, marked as unverified. **Continue from checkpoint** starts a linked attempt with a fresh session from the last commit. Role, scope and dependencies stay the same. The runtime builds the offer again before it acts and refuses it when the worktree, settings or coordinator changed, when Git work for the source still runs, or when it was already accepted. Uncommitted files stay in the source's worktree and are never removed automatically. The new **Steps** scenario makes the first agent stop in step 2 of 3. Tests covered a runtime restart before and after acceptance, one owner, no repeated step, dependants moved to the new attempt, a changed write policy and the timeline. The mock sends nothing, so the checkpoint text in `src/handoff.rs` has not reached a real agent. A handoff of a running worker needs a cancel first, and work without a worktree cannot be handed off.

**Codex CLI preview** — Off on a fresh installation. Select a trusted local executable in Settings → Codex CLI → Check & enable. Use agent ID `codex` or a coordinator profile with `adapter: codex` in Ask or Plan. Review the prompt, project name, role and resolved context before choosing **Send to Codex**. Only the supplied text goes to an ephemeral, read-only run in a temporary folder. No interactive requests, project writes or automatic retries. The approved synthetic Ask and Plan passed on macOS arm64 dev with Codex CLI 0.180.0-alpha.5.1 using the local login. Ask cited the reference and reported 7,587 input and 14 output tokens. Plan reported 7,708 input and 238 output tokens. The UI was killed while Plan ran. The same provider thread completed the Plan with one valid work item. No Task was launched. A cold restart after completion restored both workers without resubmission. The temporary project stayed unchanged. The opt-in test lives in `tests/live.rs` and never runs in CI.

**Codex accounts** — Settings registers existing, signed-in Codex homes with local labels. Each flavor keeps its own `codex_accounts` list in `settings.yaml`. See [Codex accounts](README.md#codex-accounts) for setup. The CLI manages credentials. The journal stores opaque profile references. Removing a profile never signs the user out. A named profile can enable the CLI even if the default is signed out. An assignment overrides a worker default, which overrides the project, then the CLI default. The review, task, Sessions and expanded timeline show the selection. **Check sign-in** checks locally. Token counts do not reveal remaining quota.

**Quota recovery** — Explicit exhaustion stops the affected attempt and queued work on the same profile under **Need Input**. Those workers release their slots without releasing dependent work. A different profile can proceed. Review the original context with **Review with …** and choose **Switch & send to Codex** to create one replacement in the same task. The first attempt stays visible. Never rotate or resend automatically. IPC tests use two simulated homes, one slot, three initial workers, two restarts, independent sign-out, changed references, duplicate review rejection and history privacy. A Plan changed from its named project default to the CLI default before dispatch. After a restart it still waited behind a blocking task. The replacement was the sole proposer and exactly one prompt was sent. GPUI tests use the fixture too. The live test used only the default login. Real multi-account identity isolation, quota errors and provider balances remain unverified.

**New Task** — Ask, Plan and Task share one prompt. Switching modes discards the review. Carrying a completed answer or plan forward opens an editable draft. Task still requires explicit review and start in the desktop and runs only on the mock. Missing mode values in older journals mean Task. The desktop flow test edited each prompt, retained separate models for two instances of one role after deleting the middle instance, and verified that only the reviewed Task launched.

**Files in the prompt** — Typing `@` in Ask, Plan or Task lists files of the selected project below the prompt. Up, Down, Enter and Escape work from the keyboard. The prompt text is the only source, so references follow mode switches, carried drafts and project changes. Hidden files, files ignored by Git and links are not listed, and the list stops at 20,000 files. Referenced text files up to 512 KiB join each worker's resolved context and the review rejects missing or unreadable ones. Words that look like a path without a match only show a note. Pasted images, copied files and **Attach file** create private copies under `attachments/`, up to 10 files of 10 MB each. Every launch verifies their SHA-256. A copy is removed at a runtime start once it is a day old and no unfinished task needs it. The mock accepts attachments but does not read them. Codex runs refuse attachments until its image and file input has been verified. `@` references do reach Codex as text.

**Launch checks** — Every review reports the project folder, coordinator, each worker's settings and permissions, workspace conflicts and capacity together as passed, failed or unverified. Codex runs add the executable, sign-in and model access. A failed check blocks the launch and retires the earlier review token. `src/preflight.rs` shares its adapter rules with the final launch validation. The workspace check refuses any worker that could write without isolation. Only the mock scenario **Edit** writes, always in its own worktree.

**Coordinator relocation and missing references** — A cold start with a moved folder keeps the saved path, explains the problem and accepts a new location. A failed choice leaves the selection unchanged. Workers and Agents show which projects and sessions use each entry. Coordinator and the project settings list missing roles and agents. Running sessions keep their snapshot.

**Task history folder** — Off by default and set per project. Each task started after opting in becomes a Markdown summary with YAML metadata. New summaries exclude prompts, replies and worker output. Files made by older builds are unchanged. The IPC test covers consent, withdrawal, an offline folder, retry after restart and exactly one file per task. It rejects the coordinator, another checkout of the same remote, project folders and Mandoor's own data. A separate switch commits each summary to the folder's own repository with the user's identity. Tests cover a shared repository, a locked index, a push-capable hook, signing and unrelated staged files. Pushing is not implemented. Journals written by this build need this build or newer.

**Git coordinator** — Settings fetches the default branch of an https, ssh or file address into `coordinators/` under the flavor's local data. Each commit gets its own validated folder. Updates run only on request and switch the selection after validation. A broken or offline source leaves the current coordinator working. Addresses with embedded credentials, options or helper programs are rejected. Tests use local repositories. A fetch from GitHub has not been run. Older copies are not removed, and a branch or tag cannot be chosen yet.

**Keyboard access** — Sidebar links, buttons, Overview rows and graph nodes accept Tab, Enter and Space and show a focus ring in both palettes. The desktop test reaches 41 controls in the test project's settings without changing text. Tab previously stayed trapped in multiline fields. VoiceOver and other screen readers are untested.

**Process supervision** — The runtime commits the reviewed launch and process identity before releasing the prompt. Sessions and task details show process health, quiet time and provider-reported token counts. The CLI fixture covers duplicate thread IDs, changed project names and references, stalled invalid streams, slow clean shutdown, login failures, cancellation with descendants and recovery. A dispatched attempt interrupted by runtime loss holds its slot until **Verify stop & mark failed** confirms the old process has ended. Queued work retains its reviewed settings. A one-slot restart test admitted the queued worker exactly once.

**Updates** — Settings checks GitHub Releases at startup and on demand. Numeric versions, platform assets, offline handling, Later, tampered downloads, unsigned packages, idle runtime exclusion and atomic bundle exchange have fixture coverage. Smoke tests use a local offer. The macOS installer requires a signed distribution build, the compiled signing team and a GitHub SHA-256 digest. Windows, Linux and ad hoc builds support discovery and opening the release page. No real signed upgrade has been run.

**Input and cancellation** — Each queue links to the exact worker. The prompt, project, task, instance, agent, wait and optional deadline sit beside its controls. Text and choice drafts stay in the same window across navigation and polling. They are discarded on request or session replacement and never saved. The runtime records typed outcomes for mock replies without their values. On IPC loss the desktop checks the next snapshot, reports the open, closed or uncertain state and never resends the action.

**Mock request coverage** — A load test sends 42 mixed requests across two projects with six and nine slots and a global limit of twelve. It restarts between batches, delivers replies in reverse order, rejects crossed request IDs and duplicate replies, and checks that one declined approval does not dismiss the rest. The mock supports text, clarification, single and multiple choice, confirmation and approval. Unknown and authentication requests block without a reply field. A ten-worker restart test restored seven pending requests, rejected invalid options and credential input, accepted out-of-order replies and left the unrelated approval pending. **Cancel worker** targets one instance and session. Tests verified stale reply rejection and admission of one queued worker after cancellation. A mixed mock and CLI fixture task retained its one slot until the cancelled CLI stopped. The project setting **Simulation reply timeout** is optional, in positive seconds. New tasks snapshot it. An expired mock request fails just that attempt, releases its slot and holds dependent work. Recovery uses the original deadline. Declined and expired requests require new answers on retry. Codex, quota, integration and release decisions are unaffected.

**Recovery** — The runtime accepts up to eight concurrent local client exchanges. Partial frames have a three-second read deadline and never change state. Socket reads and writes run outside the scheduler. Completed commands reach one writer. An IPC test leaves two clients mid-frame while workers advance, discards two complete responses, restarts the runtime and checks both receipts and duplicate rejection. Both macOS flavors passed the mock runtime loss test with two pending requests and two queued workers. Two restarts retained the same IDs, slots and order. A third restart rejected the duplicate approval. Tests also cover interrupted writes, corrupted history, legacy migration and a missing approval acknowledgement. Sessions shows restored workers, confirmed steps and available actions.

**Runtime that survives a failed save** — The runtime used to end, together with the work of every project, when one journal write failed. Now results that workers already reported wait in memory and are saved once writing works again. Meanwhile nothing new starts, every action is refused and the window shows the reason. An error in the step of one worker is undone for that worker only, which stops with the reason. An external process in that state is asked to stop and keeps its slot until it has ended. Tests made the data folder read-only while a Codex fixture finished. Its answer arrived afterwards, from one prompt, and an open question kept its ID. **Kill** and **Cancel** are refused as well while nothing can be saved. Decide on an emergency stop before an adapter may write files. If marking a worker as failed cannot be recorded either, the runtime still ends, as before. The code is in `src/journal.rs`.

**Format versions** — Every command names a protocol version, and the outer form of a command stays the same for good. A newer window replaces an older runtime once it is idle, and otherwise names the version that still has work. It never stops a newer one. The journal is now version 3, because version 2 had gained new kinds of events without a new number. Sample journals from `88cfe47` and `1624bbd` open and upgrade in `tests/formats.rs`. The same test fails when a command or event is added, removed or renamed without a new version. It cannot see a changed field. Builds from before this change have no protocol version, so a window can only report that their runtime does not answer.

**Standard workflow** — The local starter coordinator loads 12 editable roles, shared independent review rules, `SDLC.md` and `ORCHESTRATION.md`. The last one tells workers how to split work, stay in separate workspaces and combine results. Mandoor does not enforce it yet. These instructions guide assignments. **Dependencies and release** and **Read-only Git checks** — The mock records the exact combined commit for a write-denied worker that depends on all Edit items, including indirect dependencies. Git checks run outside the scheduling thread and share one observation per task. Admission and submitted results always require fresh verification. While a check is active the runtime also polls about every two seconds and after restart. A mismatch fails the affected checks, closes stale prompts, releases their slots and leaves dependent work held. Retry creates new attempts. Successful results show the verified commit in the timeline and YAML history header. These observations cannot prove what an agent inspected or detect changes reverted entirely between checks. Legacy completed checks without a recorded input remain readable but cannot grant a new approval.

**Worktrees and combined results** cover what the runtime enforces.

**Dependencies and release** — Works on the mock for Task. In **Edit assignments**, each worker has a **Waits for** list. **Earlier** and **Later** are shortcuts for it. A worker starts once the items it names have completed, so unrelated work is never delayed. Unknown items and circles are rejected. If an item fails or is cancelled, only the work behind it is held and stays visible as held. **Choose another role** moves the work to a different role with the same instructions, references, scope and place in the order. It uses that role's own agent and model and is refused if the write policy differs. It uses the coordinator as it is now, without a second launch review. **Retry** starts a new attempt with the same reviewed settings, keeps the earlier attempt and releases the held work. Simulated failures succeed on retry. Older journals with stages keep their original order. **Release decision** is off by default and needs a worker with writes denied that waits for every writer. It is tied to a SHA-256 of the prompt, settings, results and combined commit. On approval the runtime checks the registered worktree, branch, commit and Git status again. A missing or changed checkout blocks approval without editing files or recording consent. Rejection remains available. New Git decisions record the exact commit in the journal, expanded timeline and optional YAML history header. Older decisions keep their original candidate IDs. Nothing is published. Reassigning an item to another agent, returning rejected work and coordinator presets remain open.

**Worktrees and combined results** — Merge selection and queue reasons are saved with the event that grants or delays access to the combined branch. Only the selected worker shows Running. A two-project test ran 24 mock workers with four and five slots, 16 requests, six Git edits and two output floods. After restarting with nine requests open, one project finished while all four requests in the other stayed pending. Both checkouts, indexes and original branches were unchanged.

**Git worktrees** — The mock scenario **Edit** makes real commits, so it needs a Git project with a commit. Each Edit worker gets its own worktree under `worktrees/<task>/<worker>` in local data and a branch `mandoor/<task>/<worker>`. Finished work is merged one item at a time into `mandoor/<task>/combined`, and dependents start from that result. The review names the base commit and warns about uncommitted files. A new commit in the project makes the review stale. A conflict keeps the last good revision, holds dependents and offers **Retry**, which starts again from the combined result. When a task completes, clean and combined worktrees and their branches are removed and the combined branch stays. Anything else is kept with its size and reason, and nothing is ever forced. Git hooks are skipped and the user's branch, index and files stay unchanged. Tests use disposable repositories and kill the runtime five times during one task. Projects without Git, without a commit or with submodules are refused for Edit. Codex still cannot write. Each worker can have a **Write scope** of files and folders. The review warns when simultaneous workers could change the same files. It also names ignored files and folders such as `.env` that the worktrees will not contain. Mandoor reads only their names and never copies them. Finished work with changes outside its scope waits under **Need Approval** until the user chooses **Accept changes** or **Retry**.

**Merge checks** — A project can set **Check after each merge**, one command that runs in the combined worktree with a 10-minute limit. A direct launch without reviewing the command is refused. If it fails, the merge is undone, the item keeps its own branch and **Retry** is offered. A check that leaves files Git does not ignore is refused. The merge owner follows journal order. A separate supervisor holds a per-task lock, enforces the original timeout and records its result under `runtime/checks/`. A replacement runtime waits, reads the recorded result and verifies the exact revision and clean worktree before accepting it. An incomplete or damaged receipt blocks further checks on that task for manual inspection. Recovery tests cover late consent, two runtime exits during a check, offline rollback and a missing supervisor outcome. See `src/workspace/checks.rs`. The check fixture uses an executable path containing a space and a quoted argument containing an ampersand. A file signal replaces timed sleeps for runtime restarts. The same timeout and descendant test runs on all platforms. The Windows shell still needs a native run. One writer at a time without Git remains open. A Developer assignment for conflicts waits for an adapter that can really edit files, because the simulation could only choose a side. Until then **Retry** repeats the work on the combined result. The code is in `src/worktree.rs` and `src/workspace.rs`.

**Timeline** — Past requests show the recorded outcome, event and local time. Approval intent and confirmation are distinct. Legacy records without receipts stay readable. Replacement delegations appear under both the original and replacement workers after a retry, reassignment or account switch. Only attempts that supplied results appear as handoff sources. The GPUI test follows the replacement and receiver links with the keyboard and copies two real combined revisions through a private test clipboard after a restart. Switching **By phase** and **By time** keeps the active worker filter and loaded event text.

**Timeline display** — Task details show the outcome, worker bars, totals and journal events. The journal records each change in the reason for a wait and the IDs that supplied results at admission. Gaps of five minutes or more show how many workers were working, waiting or needed the user throughout that interval. Only the unfiltered list shows gaps. A handoff appears under either worker and opens the receiver. A 64-worker dependency test checks that a stopped ancestor is identified even when many paths lead back to it. Unchanged waits add no new events. Scope consent and merge verification extend the bars through integration. Release decisions count toward task duration. Cleanup and failure acknowledgements do not. Expanded rows open the exact worker, request or combined commit. Closed requests stay read-only. Back or Escape restores focus, scroll and answer drafts. Filters, groups of repeated progress reports, 60-entry pages, new counts, jump controls and copying use the visible events. Worker claims are marked as unverified. Older delegations can show **No reason recorded**. **Larger text** sets a minimum of 150% and honors higher GPUI text scales. The desktop fixture checks 20 workers and 500 events at 870 × 560 in both palettes plus an arrival while reading. AppKit requested the accessibility tree and the test verified button roles, labels and keyboard focus for two instances of one role. The retry test changed the role's name after a restart and compared the entire timeline. VoiceOver speech, independent reading comprehension and native Windows and Linux displays still need testing.

**Desktop status icons** — Both rebuilt macOS arm64 debug bundles ran simultaneously under one temporary data parent. Each rendered 15 views, reported its own menu bar position and closed its temporary runtime after verification. Repeated Open commands restored one connected window per flavor. The Windows and Linux icon modules passed cross-target compilation checks. Native menu interaction and Linux panel fallback still need verification.

**2027-01-01 · Verification** — Each macOS arm64 flavor passed 97 distinct regular tests across the full suite and follow-up runs, plus four desktop IPC tests. Each Intel macOS flavor passed 81 distinct non-desktop tests under Rosetta, including all eleven worktree cases. The timeline exercise covers one and three project slots, a failed attempt, its replacement and the results that reached the last worker. These checks verify which clues are present. They cannot measure how quickly a reader understands them. The ten-worker IPC fixture kept seven requests open while the keyboard submitted text, rejected one approval and approved a sibling in another task. The mock and CLI fixtures ran with temporary data. The approved live Ask and Plan were not repeated. Formatting, three standalone fixture checks, Clippy with warnings denied and release-profile desktop checks passed. The core, tests and fixture sources compiled for macOS arm64 and x64, Windows MSVC x64 and Linux GNU x64. Both flavors passed Intel macOS desktop compilation. Windows and Linux core targets passed Clippy. Native Windows and Linux execution, real system clipboard transfer, file selection and spoken VoiceOver output still need verification.

**Desktop test reliability** — Run the five desktop IPC tests one after the other. Use `cargo test --locked --test ipc -- --ignored --test-threads=1` for that suite. Add `--features production` before `--test` for prod. The release test opens two tasks with the same description from **Overview** and **Need Approval**, rejects one and approves the other using the keyboard. It checks the badge counts, candidate IDs and decisions after restart. The separate ignored live test spends provider quota and requires explicit consent. Keep the pointer out of the test window. A previous run changed pages unexpectedly. Other timeouts came from macOS not drawing a covered window. Smoke tests now draw covered windows themselves without taking focus.

**Dashboard** — A worker can release its slot while its changes still need consent or integration. Dashboard, queues and task details show that status and any integration failure. Overview lists pending release decisions separately. Unresolved work and release decisions prevent project removal, path changes and idle shutdown. A macOS mock run with five projects and eight workers opened in Overview with three active projects. Revealing the two idle projects preserved the expanded row. Selecting Tester opened its pending approval. Network showed four connected roles out of twelve. The eight markers stayed distinct in this layout. Four animated states, pause, reduced motion, failure acknowledgement and role expansion remain available.

**Permissions** — The project editor shows policy, agent and model sources, capability limits and local removal impact. Reviewed launches reject changed settings or references. Both builds read YAML and discover roles from the shared checkout. The mock adapter changes files only in the **Edit** scenario, inside its own worktree.

**Release checks** — Both rebuilt local v0.1.0 macOS arm64 apps passed ad hoc signature, Info.plist, flavor identity and archive name checks. Each loaded 12 roles from the selected checkout. Both debug bundles contain icons byte-for-byte identical to their flavor’s ICNS assets. Verified identifiers are `local.mandoor.dev` and `local.mandoor`. The local coordinator supplied 12 roles and no agent profiles. The model picker tests used a temporary YAML profile. The shared checkout was not edited. Both passed `--check-codex` against the installed CLI without sending a prompt. Dev already had a CLI path configured before this session. Prod had no CLI path. Neither flavor's settings contain test profiles. All live and fixture runs used temporary data directories. After building both flavors, run `cargo test --locked --test packages -- --ignored`. This starts both packaged runtimes under one temporary data parent and checks identity rejection, independent settings, journals and histories, opposite decisions for matching request IDs and stale replies after restarting in reverse order. The dev runtime is also stopped with input and approval pending. Prod completes its input independently. Dev restores both request IDs and neither journal nor summary contains the answer text. The test passed locally with both dev and prod clients. The desktop CI workflow includes it. Prior packaging tests used a temporary v0.1.0 tag, rejected a mismatched tag and rejected a dirty checkout. No submission or publication was performed.

**Planning** — Launch review reports how many assignments still match the completed plan. The runtime verifies the project, proposing worker, item positions, roles, instructions, scopes and dependency links against the saved proposal. The launch event records the original plan, item number and worker for matches. Edits, additions and items that depend on changed results are attributed to the user. A **Plan** result can end with a list of work items holding role, instructions, write scope and dependencies. **Draft task** checks the list and fills in **Edit assignments**, where the user edits and reviews it. Nothing starts by itself. A list with an unknown role, an unsafe path, a circle or an unknown field is not used. The form says why and keeps the plan as text. Only the first worker of a plan proposes a list. The code is in `src/proposal.rs`. The mock writes a fixed list. The Codex prompt asks for one and includes the project's role IDs, and the live synthetic plan produced one valid work item without starting it.

**Project worker controls** — Project, worker and assignment model selectors search the agent profile’s optional YAML `models` list. See [the setup guide](README.md) for the format. The default, inherited value and custom IDs remain available. Model discovery and authorization are separate from this list. Searchable multi-select comboboxes cover default roles, project and worker references, and assignments. Each role has an enabled switch. Both macOS flavors passed the isolated GPUI keyboard test in both palettes, including typing a filter, keeping a hidden selection, deselecting a role, Escape, Tab and Space. A separate keyboard check selected Tests on one request and Tests plus Documentation on another. Each draft stayed independent during polling. Native CI now runs this check. Confirm visual focus and file picker behavior on native desktops.

**Native CI** — The [branch workflow for 88cfe47](https://github.com/srctool/mandoor/actions/runs/53124412542) passed on macOS. Linux stopped at the icon conversion Clippy check. Windows failed when fetching the temporary Git coordinator. This working tree uses fixed-size pixel chunks and file URLs built by the URL library, including for paths containing spaces. It also normalizes Windows drive paths for Git. Verify with a new native run after the changes are published. Pull request 1 merged that commit into `main`. Pull request 2 merged these fixes. Its [native run](https://github.com/srctool/mandoor/actions/runs/53173237858) then stopped on Linux and Windows at one Clippy error in `src/ui/sounds.rs`, before any test ran there. The fix is committed locally on `adapter-foundation`. The desktop code cannot be checked for those systems from a Mac, so only a new native run can confirm it. macOS passed every check except `paused_work_resumes_only_in_an_unchanged_worktree`, which timed out in all three runs and is not fixed yet. It waits for the short moment in which a worker awaits its update, and both workers had already finished there. The likely cause is the test and not the product, but that is unconfirmed. Fix this first.

**Kill** — Task details and the **Running** list offer **Kill task**, and each open worker of a larger task offers **Kill worker**, both behind one confirmation. The kill is saved before anything stops. Queued workers end at once, open requests close without approval, later replies and results are refused, and a restart continues the kill. A merge check that is running is stopped together with its child processes, and the combined branch returns to the last good revision. A worker shows **Killed** only after its Git work and merge have ended. If that cannot be confirmed, it shows **Kill not confirmed** with the reason, keeps its slot and the lock on the combined worktree, and can be tried again. Killed work cannot be retried, handed off or accepted, and its files stay in its worktree. Tests covered running, queued, interrupted, waiting and merging workers, a runtime loss right after the kill, an unconfirmed stop, and another task that kept running. CLI fixtures for Codex and Claude Code lost their process and its child before they showed **Killed**. The Hermes fixture shows **Kill not confirmed**, because its gateway can go on after the client ends. If the runtime is lost, the process of an external worker can survive it. The journal records when each process started. A later runtime ends a killed survivor only if its ID, start time and process group still match, and otherwise signals nothing and keeps **Kill not confirmed**. Tests covered a kill before and after the loss. Linux uses the boot ID and start ticks, which have only been compiled, and Windows jobs end with their runtime. The code is in `src/kill.rs` and `src/codex/process.rs`.

**Restart with corrections** — After a confirmed kill, the task details offer an optional reason and **Restart with corrections**. The review shows each item that starts again with its effective context, the original brief and the correction. The new attempt is linked to the killed one, uses a fresh session and starts from the newest combined revision. Nothing the killed attempt said, and no approval it had, is carried over. The runtime builds the restart again before accepting it, and asks for another review if the project or its settings changed. Finished work is not repeated. This works for mock tasks, the only ones that can write.

**View and discard killed changes** — **View changes** lists what each killed worker left in its own worktree: its branch, commits, committed files, files it never committed and files that Git ignores. It only reads. **Discard changes** asks once more, then deletes exactly those worktrees and branches. The runtime compares the commit, file names, sizes and write times with what was shown, both when it accepts the request and right before it deletes. Anything that changed in between is kept and needs another look. A worktree that the user locked is kept with the reason. The combined branch, other workers and the user's checkout stay as they are, and a later runtime finishes a deletion that was confirmed.

**May be off track** — While a writer with a write scope runs, Mandoor looks at its worktree about once a second. Files outside the scope appear beside **Kill worker**, in the **Running** list and in the timeline, up to 20 per worker. The worker keeps going, and its result still needs **Accept changes** at the end. The mock scenario **SlowEdit** leaves its change uncommitted for a few seconds to show this. Repeated failing steps and reports of files that do not exist are not detected yet, because the mock reports no steps or tools. The code is in `src/workspace/drift.rs`.

**Worker specializations** — `specializations` in `coordinator.yaml` gives a role one broader parent and the files that suggest it. A project adds its own with **Add specialization** or **Specializes worker ID**, on top of shared or local roles. Instructions run once from the broadest role to the selected one, then the project, its worker settings in the same order, and the task. A write restriction on a broader role always holds. Its agent, model and enabled switch do not pass down, so a project can enable only the specialization it needs. Cycles, missing parents and more than eight levels are refused. Removing a worker names the ones that build on it, and **Duplicate** makes a copy that follows nobody. The review compares declared file names with the folder each work item changes, moving up to the project root, and offers the closest enabled role of the same family with the file as evidence. It offers nothing when the answer is unclear, and changes nothing until the user chooses **Use**. Tests covered a repository with a Godot module and a Rust backend, a manual choice, reassignment and a handoff on the mock. **Target platforms** in the project settings offers Android, iOS, Linux, macOS, Web and Windows, apart from any engine or role. The choice joins each worker's context and its preview. The starter coordinator does not define specializations yet. The code is in `src/config.rs` and `src/suggest.rs`.

**Add Context, Steer and Pause** — While a mock task runs, **Add Context** and **Steer** open one editor from the task or a worker. The user chooses the instances, writes the text, names project files and reviews the exact message before **Send update**. A changed file, an edited text or a worker that ended needs a new review. The runtime saves the update first, delivers in order to the reviewed session and shows a receipt per worker. Queued work gets it before its first step. A receipt lost in a restart becomes **Unconfirmed** and is never sent again, and a kill or cancel closes what was still queued. **Pause** lets a running step end, starts nothing new and keeps the slot and the worktree, also after a restart. **Resume** first delivers what is waiting. If a paused worker already has a worktree, it must still be on its starting commit without edits. Otherwise **Resume** refuses and the worker stays paused, so a foreign change cannot become its result. An edit that ends without confirming its latest correction stays out of the combined branch, also when a restart lost the receipt. The work that needs it waits, and **Retry** starts a new attempt. That attempt never gets the old correction by itself, and its card says so until the user sends an update. Codex workers refuse updates and say why. The timeline names the recipients but not the text. While the user types, the editor suggests recipients from worker names or numbers in the text, files inside a write scope and who uses those results. It gives the reason and selects nobody until the user chooses **Select the suggested workers**. It does not read coordinator rules or suggest plan changes yet. Images, `@` completion in this editor and continuing an agent without live input in a fresh session are also missing. The code is in `src/steer.rs`.

**Prepare, first part** — New Task has **What must be true at the end**. Each result names an owner, a check and, if wanted, another worker who checks it. Start is refused without an owner or a check, when the author checks their own work, or when the reviewer does not wait for the author. The review opens with **Ready to start**, **Need Input** or **Blocked** and the first reason. Any open question can be marked **Required**, which holds a **Task** but not a **Plan**. Each worker gets only the results it delivers or checks, and a retry, another role, a restart or another agent gets them again. The task page shows where each result stands and says that no check has run in the simulation. The same rules apply to work proposed by a Plan, because both go through one review. A **Plan** can propose results with each work item. They fill the form like the items do, and a missing check or a wrong reviewer still holds the start. The request to a real planning agent now asks for them too. Only the Codex fixture has received that longer request, not the live CLI.

**Findings and Return for correction** — When a reviewer ends, the runtime saves per result whether it passed, what was observed, both attempts and the combined commit. A finding about an earlier attempt is ignored, and a pass on an older commit asks for another check. On a rejected result, **Return for correction** first shows who runs again: the owner with the correction, and every worker that used its result. Other finished work stays. It refuses while one of them still runs, and when anything changed since the review. A test rejected one of two results in real worktrees, restarted the runtime after the return and got one correction, one new check and a pass on the new commit. The user's checkout did not change. The simulation decides what a reviewer finds, so a real adapter must still supply the evidence. An unmet result without a reviewer does not hold the task. The code is in `src/criteria.rs`.

**Replan** — While a mock task runs, **Replan** changes work that has not started: its instructions, write scope and what it waits for. A result can change too while its owner and reviewer are both waiting. The review lists every difference, and the rules for a new task apply again. **Apply these changes** refuses when a worker started or a setting changed since the review. Started work keeps going and can only be steered or returned for correction. A test changed three waiting workers and restarted the runtime, and the independent one then finished while the first was still running. **Add work for** adds a worker with any enabled role that runs on the mock. **Remove** takes waiting work out of the plan, but only when nobody else and no result still needs it. Removed work stays in the task as cancelled, so its number is never used again. **Add a result** and the choices under each result set its text, check, owner and reviewer, as long as those workers have not started. Added work runs the plain simulation and edits no files. To change a role, remove the work and add it again. The review does not list checks to repeat, because nothing that ran can change. The code is in `src/replan.rs`.

**Sounds, first part** — `src/sounds.rs` chooses at most one sound per look at the task state, the most urgent first and at least two seconds apart. A worker that fails while others continue is silent, nothing repeats, and a request that closed during the gap is not announced late. Opening the app plays one sound if something still waits. **Settings → Sounds** has a main switch, volume, and **Preview** and a switch per event, saved in the flavor's `settings.yaml`. The sounds are short tones made in code, so they need no license. Playback works on macOS until the user quits the UI, also with the window closed. **Mute sounds** in the status icon menu shows and changes the same saved choice, also without a window. A test sends the menu command but does not click the menu itself. Tests choose sounds but stay silent, and nobody has judged by ear yet whether the sounds are easy to tell apart. An optional reminder, off by default, repeats every five minutes while a request waits and stops when the last one closes. Focus, Windows and Linux are missing.

**Resume here** — Updated 2027-01-02 at 00:51 WIB. Keep this single checkpoint. Provider runs on fixtures, Project Memory, the Product Owner interview, the mock checkpoint handoff, Kill, **Restart with corrections**, **Discard changes**, the scope warning, Project Memory search, worker specializations, target platforms, **Add Context**, **Steer**, **Pause**, results with owners and checks, **Return for correction**, results proposed by a Plan, **Replan**, suggested recipients, the worktree check on **Resume**, the rule for unconfirmed corrections and **Sounds** with its reminder and the notice about missed updates (v0.74) passed on macOS arm64 dev and prod: 137 regular tests and five desktop tests per flavor, Clippy with warnings denied and compile checks for the other platforms. Version 0.75 passed 146 regular tests and five desktop tests per flavor, the isolation test with both rebuilt packages, Clippy for both flavors and for the Windows and Linux core, and the Intel compile check. Nobody has looked at the message about failed saves or the notice about missed updates on screen yet. One desktop run on 2027-01-01 opened **Need Approval** by itself during the release step and passed on every later run, so watch for it. Worktree tests can time out when several builds run at once. Version 0.79 passed 152 regular tests and five desktop tests per flavor, the isolation test with both rebuilt packages, the Intel compile check and Clippy for both flavors and for the Windows and Linux core. Pull request 2 is merged. The work after it is committed locally on `adapter-foundation`, and pushing needs authorization. Next: neutral adapter events before any live Claude Code prompt. After that: a reviewed continuation in a fresh session for agents without live input. It sends a new prompt, so build it on the existing provider review (`ReviewAccount` and `Pins`) and test it with the Codex fixture only. Ask the user to listen to the previews. Before any live Claude Code prompt, verify isolation of hooks, workspace discovery, writes and session storage separately. Decide the Hermes route first. Step 4 still needs spoken VoiceOver and the [one-minute reading exercise](README.md#desktop-verification). Step 3 needs native Windows verification of the quoted check and descendant timeout.
1. A live test of cancellation or runtime loss during a run needs fresh consent for additional synthetic requests. The approved Ask and Plan have already run. Keep Codex Task disabled until workspace isolation and interactive approvals are verified.
2. Check a native workflow for the next branch before merging it into `main`. Publication and merge need authorization. A signed upgrade and rollback need Developer ID credentials and two authorized tags.
3. Writing directly in a project without Git needs a decision because the mock has no rollback there. An integration assignment for conflicts and step 6 need an adapter that can edit files.

## 1. Objective

Build a lightweight desktop application in Rust and GPUI to coordinate multiple AI coding agents and workers across multiple projects, with persistent execution and configurable local or Git-backed configuration and history.

**Parallel orchestration** is a core advantage of Mandoor. One task becomes several work items that agents complete at the same time in separate Git worktrees. Mandoor combines the results and verifies the combined revision. Sequential work is the exception and always shows its reason.

**Dynamic handoff between agents** is another core advantage planned for Mandoor. If an agent reaches its quota, becomes unavailable or another agent is better suited to the next step, the user can move the same work item to a different agent. The receiving agent picks up from the last verified checkpoint with the relevant context, so the user can continue without restating the brief or repeating completed work.

**Project Memory** will let users carry decisions across tasks and sessions. Mandoor will look up relevant project knowledge first, so users can avoid repeating the same brief and agents can focus on the files that need checking.

**[Prepare before execution](#prepare-before-execution) (proposed)** lets a user describe an outcome and review how Mandoor will divide the work, what each agent needs and how the team will prove the result. If a check fails, Mandoor can trace it back to the responsible assignment.

**[Live Task Steering](#live-task-steering)** will let users add context or redirect work while a task runs, even when no worker has asked a question. Users can see who received each update and which results need another check.

**[Starter coordinator](#starter-coordinator)** will let a team reuse specialist roles, skills and workflows across projects. Mandoor will show why it recommends each assignment and let users simulate the plan before spending provider quota.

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

### Starter coordinator

The app already supports [worker specializations](#worker-specializations). The starter checkout has 12 general roles. The requirements below extend that checkout and the Mandoor loader. Keep existing projects and custom coordinators usable without any of the new definitions.

#### Starter worker specializations

- [ ] In `mandoor-coordinator`, add Markdown roles and declare their parents in `coordinator.yaml`. Start with **Developer → Mobile Developer → Flutter Developer** and **Developer → Backend Developer → Go Developer**. Cover the other [Developer paths](#worker-specializations) in subsequent batches. Give each specialist a scope, required inputs, deliverables, checks and conditions for asking for help.
- [ ] Specialize Reviewer by technology, Tester by platform and test type, Architect by domain and DevOps by infrastructure. Start with Flutter and Go reviewers, a mobile tester and an API contract tester. Add Migration Specialist under Developer for migration planning, execution and recovery. Keep independent review in a separate non-author session.
- [ ] Add the following roles to the starter catalog. Offer each only when its responsibility applies. An Integration Engineer specializes Developer and follows the existing integration and authorship rules.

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

- [ ] Give each skill a stable ID, applicability criteria, instructions and expected evidence. Let several roles reference the same skill. Resolve each selected skill once per worker and show its source. A skill grants no tools or permissions.
- [ ] For Flutter, offer Dart, state management (Riverpod, BLoC or Provider), Clean Architecture, widget testing, performance optimization and internationalization. Select the relevant subset for the assignment. A Riverpod screen should receive Riverpod guidance without loading BLoC and Provider too.

#### Workflow presets

- [ ] Recommend a preset from the brief and project context. Explain the match and let the user choose another preset or plan manually. Expand it into ordinary editable work items in [Prepare](#prepare-before-execution). Keep independent work parallel, use the smallest team that covers required checks and flag a missing owner before launch.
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
- [ ] Check relevant manifest contents before recommending a technology. For example, confirm the Flutter SDK dependency in `pubspec.yaml` so a Dart-only package does not select Flutter. Respect disabled roles, explicit assignments and project settings.
- [ ] Assemble each worker's context from shared rules, project knowledge, inherited role instructions, selected skills, task instructions, verified dependency results and [live updates](#live-task-steering). Preserve the configured precedence and show the source of each part.
- [ ] Show a context budget per worker. Deduplicate repeated references, flag stale sources and surface conflicting instructions before execution. Offer a reviewable summary for long sessions with decisions, evidence, blockers and unfinished steps. If required context cannot fit, identify the excess and ask what to trim. Preserve mandatory rules and the original checkpoint.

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
- [ ] Bind **Start task** to the reviewed draft and revalidate it at launch. A changed criterion, input, assignment or base revision invalidates that review. A preview-only adapter stays preview-only. Keep project details private and apply the existing approval rules to every action.

#### How the runtime coordinates the work

- [ ] After **Start task** and each verified result, use the [existing scheduler](#plan-and-schedule) to dispatch eligible items within capacity. Give each worker its part of the brief, approved references, relevant criteria and the verified outputs it depends on. Record which attempt supplied each input.
- [ ] If a worker identifies a missing dependency, hold the affected work and let unrelated items continue. Show the proposed change and its effect on assignments, checks and permissions. Require a fresh review before applying it and reject dependency cycles.
- [ ] When verification fails, show the failed criterion, expected and observed results, revision and responsible item. Offer **Return for correction** to start a linked attempt after review. Hold affected dependents, preserve unrelated results and ask for an owner if the evidence is ambiguous. Never retry a rejection automatically.
- [ ] After a correction, rerun dependent work whose inputs changed and repeat required checks on the new combined revision. Report each criterion with its result and supporting evidence. A worker's completion message alone cannot satisfy a check. Keep release approval separate.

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

#### Project Memory and Product Owner interview

- [x] Keep confirmed decisions, their rationale, constraints, verified outcomes and open questions locally, scoped to the stable project ID and app flavor. Link each entry to its source task, date and relevant files. Save only what the user writes, never raw chat transcripts.
- [ ] Link entries to Git revisions, and offer a draft summary when a session ends for the user to confirm.
- [x] Before **Ask**, **Plan** or **Task**, retrieve only entries relevant to the current prompt and project. Check the referenced files for changes and flag stale entries.
- [ ] Flag entries that contradict each other or the prompt. Expand the search only when needed to answer the question or verify the work.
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
- [ ] Support multiple agents and multiple worker instances per agent.
- [x] Support multiple instances of the same worker role where needed.
- [x] Allow per-worker agent and model selection.
- [x] Let users choose a model from a searchable combobox with model icons in project defaults, worker settings and **New Task**.
- [x] Register multiple Codex CLI profiles by label and home. Verify sign-in on demand. Choose the profile per project, worker or assignment in **New Task**.
- [ ] Verify separate real logins, add other providers and show remaining quota where a provider reports it.
- [x] When a Codex CLI account reports exhausted credit or quota, keep the blocked work visible and offer a switch to another signed-in account. Let queued work use the new account after a fresh review. Never replay a started run automatically.
- [x] Keep each Codex account's credentials in the provider's own sign-in storage. Store only a local label and profile reference. Never write account labels, home paths or credentials to the coordinator, history or logs.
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

### Autonomy levels

- [ ] Let a project set an autonomy limit and a task choose a level within it. Show the effective level, actions that can proceed and decisions that still need the user. Preserve existing behavior when unset. A level can narrow the selected mode, adapter capabilities and permissions. It cannot expand them.

| Level | Allowed behavior within the reviewed scope |
| --- | --- |
| 0 — Observe | Read permitted context and report observations. |
| 1 — Propose | Recommend a plan or changes and stop before execution. |
| 2 — Assisted | Ask before executing each proposed work item. |
| 3 — Supervised | Schedule approved items and pause at required decisions or unexpected changes. |
| 4 — Autonomous | Coordinate execution, verification and bounded corrections within the approved plan. Escalate when a limit is reached or the plan must change. |

- [ ] Keep **Ask** and **Plan** read-only. Preserve explicit start, independent review and all required approvals, including destructive operations, sensitive external actions and publication. At level 4, limit automatic corrections to self-check failures within a reviewed attempt budget. A reviewer rejection still requires **Return for correction**. Stop on uncertain side effects.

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
| Completed / Failed / Cancelled / Killed | End the attempt and invalidate its remaining requests. |

Any nonterminal attempt can fail, lose its session, or receive a cancellation or kill request. Mark it Cancelled or Killed only after confirming that execution stopped. A killed attempt is final and appears under the **Canceled** filter with its own label.

#### Kill a task or worker

Use **Kill** when an agent ignores its instructions, invents facts or changes the wrong things. **Cancel** ends work that is no longer needed. **Kill** also covers workers that Cancel cannot stop today, and treats their unfinished output as untrusted.

- [x] Offer **Kill task** for all workers of a task and **Kill worker** for one instance. Allow it in every state that has not ended, including waiting for input or approval, rate limited, stopping and interrupted.
- [ ] Save the kill before acting on it. From that moment, start no queued worker of the task, run no new merge or check, return an unfinished merge to the last good revision, close its open requests without approving them and reject late output or results. After a runtime restart, continue the kill and never resume the work.
- [ ] End the worker's process and all its descendants immediately. Do not wait for the agent to agree or finish its step. Ask the provider to stop any work that runs outside those processes.
- [ ] Show **Killed** only after confirming that everything stopped. Otherwise show **Kill not confirmed**, name what may still be running, keep the slot and workspace lock, and offer **Try again**. Never report an unconfirmed stop as successful.
- [x] Keep the killed worker's files and commits in its own worktree for inspection. Never merge them, pass them to another worker or save them to Project Memory. Delete them only when the user chooses **Discard changes**.
- [x] Killing one worker holds only the items that depend on it. Killing a task leaves other tasks running. Work already merged stays on the task's combined branch, and its release decision closes.
- [ ] List approved actions that already ran, such as a command or a publication, and say that Kill cannot undo them. In a project without Git, list the changed files that Mandoor can identify and never revert them automatically.
- [x] Offer **Restart with corrections** for mock tasks. Start a new linked attempt in a fresh session from the last good revision, with the original brief and the user's correction. Leave out the killed conversation and its approvals, and require a new review before launch.
- [x] Warn **May be off track** when a running worker changes files outside its write scope. Show the evidence beside **Kill worker**. A warning never kills work by itself, and no warning does not mean the work is correct.
- [ ] Also warn when a running worker repeats the same failing step or reports a file or check that does not exist. This needs the tool events of a real adapter.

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
- [x] Have Mandoor inspect manifests locally within each work item's module or submodule. Use signals from `Cargo.toml`, `go.mod`, `pubspec.yaml` or `package.json` to help the coordinator suggest an enabled specialization. Show the evidence in the plan. Keep the project default when evidence is ambiguous and respect explicit assignments. Never enable a role automatically.
- [x] Show in the review how many workers can start together and why each remaining item waits. Point out overlapping write scopes and plans that run entirely in sequence.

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
- [ ] Before transferring ownership, confirm the source has stopped writing and reconcile the checkpoint with the actual workspace, including uncommitted changes. If ownership or an action's outcome is uncertain, keep the item **Interrupted** for review. Never repeat an uncertain side effect.
- [ ] Preview the context that will reach the destination and recheck its capabilities and permissions. Send only approved, project-scoped context. Keep credentials, raw provider sessions and private checkpoints out of the shared coordinator. Never transfer approval grants or broaden the original permissions.
- [ ] Start a linked attempt and a fresh session on the destination after user confirmation. Resume at the next unfinished step. Preserve authorship and review independence. Record the source, destination, checkpoint, reason and outcome in the local timeline. Recover a handoff after restart with at most one active owner.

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

- [ ] Compare similar tasks by role, agent, model and workflow. Show the sample size, elapsed and waiting time, first-pass checks, corrections, failures and verified outcomes. Link back to the attempts and distinguish mock from live runs.
- [ ] Break down reported input and output tokens by attempt, including retries and handoffs. Show estimated cost only with a known rate, currency and pricing date. Mark incomplete usage or prices as unknown. Suggest trimming duplicate context or redundant steps and compare the effect on cost and quality without skipping required checks.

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
- [ ] Preview each recipient's exact text and attachments. Recheck references, file contents, adapter support, permissions and session identity before sending. If the selection or inputs changed, require review again. Keep updates out of exported history and save to Project Memory only by explicit choice.

#### Deliver and recover

- [x] Record the update before dispatch. Deliver revisions in order per recipient, including queued workers before their first step. Show **Queued**, **Sent**, **Acknowledged**, **Failed** or **Unconfirmed** per worker. Acknowledgement requires a receipt from the intended session. Verify compliance separately through the assigned checks.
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
- [ ] Suspend only the affected operation and dependent work. Continue draining all output streams and processing events for other workers.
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

- [ ] Extend the versioned manifest with references to these resources. Resolve stable IDs and paths inside the coordinator root. Reject duplicate IDs, missing references, cycles, unsupported versions and paths that escape the root. Load existing v1 configurations unchanged. Recheck definitions and module evidence at launch. A change invalidates the review. Pin the reviewed definitions for running tasks.
- [ ] Provide a local **Validate coordinator** check and a **Simulate workflow** preview using the same loader and planning rules as the app. Show selected roles, skills, dependencies, parallel groups, checks and permission conflicts without calling a provider, starting workers, executing repository code or writing to either checkout.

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
- Every field for long text, such as the task prompt, work item instructions, project context and memory notes, must **scroll** inside the field and let the user **resize** its height by dragging. Long text never pushes the form's action buttons out of reach.

### New Task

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

For the proposed [Prepare workflow](#prepare-before-execution), show a compact summary inside **Review task**. Put unresolved decisions first. Selecting a criterion shows its owner, parallel work, dependencies and planned check. In task details, use the same list to open actual results in the timeline.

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

### Project settings → Workers & Capabilities

1. **Project context** holds shared conventions, special handling, and selected reference files for this project.
2. **Workers** lists inherited, customized, and local roles with their enabled state and agent/model assignments. Provide **Add Worker**, **Customize**, **Duplicate**, **Reset to inherited**, and **Remove** where applicable. Removing a local role shows affected assignments first. Disabling an inherited role hides it only in this project.
3. **Capabilities** shows the selected worker's effective capabilities, their source, and why a setting is unavailable. For operations the adapter can enforce, allow a project or worker to require approval or deny the operation. Block launch if a required restriction cannot be enforced.
4. **Preview** shows the exact resolved instructions, references, agent, model, and restrictions before saving or starting a task. Task creation offers only enabled roles belonging to the selected project.
5. **Project intelligence** lists detected technologies and their sources per module. Allow refresh and corrections. Show the project autonomy limit, enabled skills and per-worker context budgets alongside the applicable settings.

In **Workers**, offer **Add specialization** with a searchable parent combobox. Use toggles to enable roles per project. Show which instructions come from each level in **Preview**. Store local specializations, agent and model choices only in that project's settings.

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

### Coordinator roadmap

This track can start alongside adapter work. The first milestone needs no live provider.

| Priority | Owner | Deliverable |
| --- | --- | --- |
| P0 | `mandoor-coordinator` | Starter worker specializations, skill library, ten workflow presets and synthetic test cases in the [repository layout](#coordinator-repository-layout). |
| P0 | Mandoor | Load and validate coordinator resources, preview an editable plan and pass [coordinator tests 1–3](#coordinator-acceptance) offline. |
| P1 | Mandoor | Project intelligence, context management, [agent communication](#agent-communication) and [autonomy levels](#autonomy-levels). |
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

- [x] Declare the abilities of each adapter in `src/adapter.rs`. The engine asks for an ability, and a new adapter starts with everything switched off. One test asks the same questions of every adapter, and another refuses name comparisons in the shared code.
- [ ] **Proposed, before any live Claude Code prompt.** Add neutral events for requests, tool use and file changes. External adapters only report sessions, messages, usage and their end today. Then run one shared suite of recorded streams against every external adapter. The setup, accounts and review screens still name Codex.
- [x] Build **Project Memory** for new tasks. Save confirmed notes locally, retrieve relevant ones across restarts and flag changed references before use.
- [x] Add the conditional **Product Owner interview** to Plan and Task for marked gaps. Reuse confirmed decisions.
- [x] **Proposed Prepare workflow.** Extend the mock review with editable criteria, owners and checks. Validate a direct Task and a draft carried over from Plan using the same rules.
- [ ] **[Live Task Steering](#live-task-steering).** Build single-worker updates, pause and resume on the mock. Test delivery receipts, unsupported input and restart recovery with CLI fixtures before enabling each adapter.
- [x] Support separate per-flavor CLI setup, version and option checks, optional sign-in diagnostics and local Ask and Plan context previews for both priority adapters. Keep dispatch disabled in this phase of testing.
- [x] Connect both priority adapters to a test-only runtime with CLI fixtures. Cover the review binding, reconnection, cancellation and runtime loss without duplicate prompts.
- [ ] Integrate **Claude Code**. Verify setup, authentication, model selection and reviewed read-only **Ask** and **Plan** runs.
- [ ] Integrate **Hermes Agent**. Verify setup, authentication, model selection and reviewed read-only **Ask** and **Plan** runs.
- [ ] Test each adapter independently for cancellation, UI reconnection and recovery. Report unsupported capabilities and keep affected actions disabled.
- [x] Build **Kill task** and **Kill worker** on the mock. Cover every state that has not ended, a running merge check with a child process and a runtime restart during the kill.
- [x] Verify **Kill task** and **Kill worker** with CLI fixtures for Codex, Claude Code and Hermes Agent, including a child process and a lost runtime.
- [x] Let a new runtime end an external process that survived a kill. Verify its identity first, so that a reused process ID is never stopped.
- [ ] Verify the surviving process check natively on Linux. Do not enable **Task** for an adapter whose stop cannot be confirmed.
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
- [x] **Proposed follow-up to Step 5.** Link each criterion to its evidence and simulate [returning failed work for correction](#how-the-runtime-coordinates-the-work). Test recovery before using a live adapter.
- [ ] **Live Task Steering across workers.** Add coordinator routing, selected and task-wide updates, checkpoint continuation and reviewed replanning. Run the [steering scenarios](#live-task-steering-acceptance) on the mock before testing mixed agents.
- [x] **Worker selection.** Resolve configured [worker specializations](#worker-specializations), suggest a role per work item and verify user overrides, delegation and handoff with the mock agent.
  - [x] Verify [Godot role selection](#game-development) in a project with separate game and backend modules.
- [ ] **Starter coordinator specializations.** Verify the [P0 coordinator definitions](#coordinator-roadmap) in a Flutter and Go project. Test the preset and specialist assignments separately from the app's existing role selection support.
- [ ] **Kill and restart.** Extend the Phase 2 kill to parallel work. Keep the killed worktree apart, hold only its dependents, stop merges safely and add **Restart with corrections** and **May be off track**. Complete this before Step 6.
- [ ] **Step 6, real Task execution.** Prioritize Claude Code and Hermes Agent. Continue Codex verification independently. Enable **Task** for each adapter once it passes the Phase 2 checks for writes, approvals, kill and recovery. Start with two writers in separate worktrees in a disposable project.
- [ ] **Step 7, mixed agents.** Run Claude Code and Hermes Agent together on one task first. Extend coverage to Codex, multiple instances of the same role and workers across projects. Enable native subagents per adapter after verification.
  - [x] Test checkpoint transfer between two simulated agents.
  - [ ] Verify Claude Code → Hermes Agent and Hermes Agent → Claude Code with the approved context and a fresh destination session.
- [ ] **Step 8, evidence.** Run the same set of sample tasks sequentially and in parallel. Record elapsed time, tokens, conflicts and defects before making any speed claim.
- [x] Verify Codex account selection, independent sign-in checks, quota detection and reviewed recovery with CLI fixtures before testing additional live accounts.
- [ ] Verify multiple live logins and reviewed account switching where supported, prioritizing Claude Code and Hermes Agent ahead of Cursor and other providers.
- [x] Verify workspace isolation, concurrency limits, and mixed approval and input queues under load with the mock and disposable Git repositories.

### Phase 4 — Configuration and history
- [x] Add **Projects → Memory** to inspect sources and correct or forget notes per project. Keep memory private even when Git task history is enabled.
- [x] Add search and retention settings to Project Memory. Never delete a note without the user.
- [x] Implement Git-backed coordinator configuration and verify that fetching updates never exports local project data.
- [ ] Complete custom agent profile and worker management, including dependency checks on removal.
- [x] Add per-project specialization management in **Workers & Capabilities**. Support custom child roles, inherited instruction previews, project defaults and validation of parent changes.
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
- [ ] Rearrange screens that feel unfamiliar to follow Togok, Gitok and common desktop conventions.
- [ ] Add scrolling and a drag handle for height to every long text field, starting with the task prompt. These fields currently open at a fixed three rows.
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
- Paste a 200-line task into New Task at the minimum window size. The prompt scrolls to its first and last line, its height can be dragged larger and smaller, and the primary action stays reachable. Resizing keeps the text, cursor and attachments. Repeat with another long text field.
- Launch dev and prod in both light and dark system modes. With a form draft open, switch the system appearance in both directions. Verify that all open windows update without a restart, the draft and selection survive, and Dashboard labels and status badges remain readable.

### Coordinator acceptance

Use synthetic projects and the mock adapter. Run cases 1–3 for P0, 4–5 for P1 and 6 for P2. Keep plan simulation separate from the execution test.

1. **Validate.** Load the original 12-role coordinator and a custom one without presets. Validate every new preset and its role, skill, template, policy and checklist references. Reject a missing parent, duplicate skill, dependency cycle and an escaping path with the file and item identified. A failed update keeps the last valid selection.
2. **Simulate.** Request “Add login to a Flutter app with a Go backend.” Expect assignments for Product Analyst to define success and failure cases, Architect to identify the modules and API Designer to specify the contract. After the contract, Flutter Developer, Go Developer and test design can run together. Preview integration followed by independent Flutter review, Go review and integration tests on the combined revision, then final verification and the user's release decision if requested. Confirm the preview creates no session or worktree and makes no provider call.
3. **Execute on the mock.** Limit the project to two slots and verify dependency order, capacity and distinct authors and reviewers. Reject self-approval and stale evidence after a contract change. A one-file fix should avoid the full feature team. A Research run should leave the checkout unchanged.
4. **Check context.** Compare a Flutter module using Riverpod, a Dart-only package and a Go API. Verify each suggestion cites the correct file, each skill appears once and unrelated context stays out. Change a manifest or skill after review and require a new review. Exceed one worker's budget and verify required constraints survive summarization.
5. **Check coordination.** Restart with a pending `QUESTION` and a delivered `CONTRACT`. Reject duplicate and misdirected replies. Escalate a blocker without halting unrelated items. Test all five autonomy levels against a denied write, an approval request and an exhausted correction budget.
6. **Measure.** Count a retry and a handoff once per attempt. Hide pricing for one model and verify missing cost is visible, never treated as zero. Compare quality and token use for the same brief with and without duplicate context.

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

- How to run Hermes Agent so that Cancel and Kill stop its work and the absence of tools can be verified. The `chat` command cannot do either.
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

- NEXT.md is the evolving source of planned product requirements and implementation direction.
- Add new requirements as they are agreed; update affected sections and acceptance criteria.
- Keep proposed decisions distinguishable from confirmed requirements.
- Mark checklist items complete only after implementation and verification.
- Do not implement speculative future features solely because they appear as open decisions.

### Changelog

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
