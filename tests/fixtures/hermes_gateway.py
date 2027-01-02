"""Exercise installed Hermes inside a disposable profile. Never call prompt.submit."""
import asyncio
import json
import os
from pathlib import Path
import sys
from types import SimpleNamespace
from urllib.parse import urlsplit
from urllib.request import url2pathname

root = Path.cwd().resolve()
home = root / ".hermes" / "profiles" / "isolated"
work = root / "work"
assert Path(os.environ["HOME"]).resolve() == root
assert Path(os.environ["HERMES_HOME"]).resolve() == home
params = json.load(sys.stdin)
phase = params.pop("_offline_phase", "probe")
assert phase in {"probe", "crash", "recover", "child"}
if phase in {"recover", "child"}:
    assert home.resolve(strict=True) == home and work.resolve(strict=True) == work
else:
    home.mkdir(parents=True)
    work.mkdir()


def offline(event, args):
    if event in ("socket.connect", "socket.bind", "socket.getaddrinfo", "subprocess.Popen",
                 "os.system", "os.exec", "os.posix_spawn"):
        raise OSError("Offline gateway test")
    if event == "open" and (args[2] & (os.O_CREAT | os.O_TRUNC | os.O_WRONLY | os.O_RDWR)):
        path = args[0]
        if not isinstance(path, int) and path != os.devnull and not Path(os.fsdecode(path)).resolve().is_relative_to(root):
            raise RuntimeError("Write outside disposable home")
    if event == "sqlite3.connect":
        name = str(args[0])
        if name.startswith("file:"):
            uri = urlsplit(name)
            assert not uri.netloc
            name = url2pathname(uri.path)
        assert name == ":memory:" or Path(name).resolve().is_relative_to(home)

sys.addaudithook(offline)
sys.path.insert(0, sys.argv[1])


def observed_inventory(agent, epoch, cwd):
    # Banner helpers can turn failed lookups into empty collections. Read
    # the actual registries and let a missing field or failed lookup abort.
    from hermes_cli.config import get_hermes_home
    from hermes_cli.plugins import get_plugin_manager
    from tools.mcp.manager import get_mcp_status
    from tools.skills_tool import find_all_skills
    assert get_hermes_home().resolve() == home
    assert agent.skip_context_files and not agent._memory_enabled
    assert not any((home / "hooks").iterdir())
    assert (home / "state.db").resolve(strict=True) == home / "state.db"
    return dict(profile_id=str(home), session_id=agent.session_id,
                authority_epoch=epoch, cwd=str(cwd),
                provider=agent.provider, model=agent.model, tools=len(agent.tools),
                toolsets=len(agent.enabled_toolsets), skills=len(find_all_skills(skip_disabled=True)),
                mcp_servers=len(get_mcp_status()),
                hooks=sum(map(len, get_plugin_manager()._hooks.values())))


def check_child():
    """Replay only the synthetic empty launch in a fresh interpreter.
    Use the installed managed worker and actual agent constructor. Owner RPC,
    approval transport and route credentials are stubs. Never run a turn.
    """
    from unittest.mock import patch
    from threading import Event
    from agent import managed_worker as managed

    frame = json.loads((root / "synthetic-turn").read_text(encoding="utf-8"))
    scope = frame["scope"]
    expected = json.loads((root / "worker-claim").read_text(encoding="utf-8"))
    assert all(scope[k] == v for k, v in expected.items())
    assert scope["profile_id"] == str(home)
    scope.update(pid=os.getpid(), secret="offline-only")
    frame.update(api_key="offline-only")
    managed.validate_bootstrap(frame)
    assert frame["safe_mode"] and frame["ignore_user_config"] and not frame["text"]
    # Bind before importing any gateway, config, model or tool modules.
    # execute() normally does this at entry. Hermes only permits one bind.
    managed.bind_worker_policy(frame)
    import agent.runtime_session_store as storage
    from gateway import session_worker_construct, session_kanban
    from run_agent import AIAgent
    reviewed = json.loads((root / "inventory").read_text(encoding="utf-8"))

    def rpc(method, **params):
        assert all(params[k] == v for k, v in scope.items() if k != "epoch")
        if method == "worker.adopt":
            assert params["session_id"] == reviewed["session_id"]
            return {"owner_epoch": scope["epoch"]}
        if method == "worker.persist":
            if params["operation"] == "compression.context":
                return {"session": None}
            if params["operation"] == "compression.history":
                return {"messages": []}
        raise AssertionError("Unexpected RPC")

    def send(kind, **params):
        assert kind == "ready" and params["pid"] == os.getpid()

    class Stop(Exception):
        pass

    def check_turn(agent, current, history):
        from agent.runtime_cwd import resolve_agent_cwd
        assert not history and current is frame and not current["text"]
        assert agent.persistence is None and isinstance(agent._session_db, storage.RuntimeSessionStore)
        assert agent._session_db.scope == scope
        assert agent.session_id == scope["session_id"]
        actual = observed_inventory(agent, scope["epoch"], resolve_agent_cwd())
        assert actual == reviewed
        (root / "worker-inventory").write_text(json.dumps(actual), encoding="utf-8")
        raise Stop

    route = dict(api_key="offline-only", base_url="http://127.0.0.1:1/v1")
    controls = SimpleNamespace(stopped=Event(), approval=None, clarify=None)
    try:
        with patch.object(managed, "bind_worker_policy", lambda f: None), \
                patch.object(managed, "WorkerControls", return_value=controls), \
                patch.object(storage, "WorkerRPC", return_value=rpc), \
                patch.object(session_worker_construct, "worker_route", return_value=route), \
                patch.object(session_kanban, "run_worker_turns", check_turn), \
                patch.object(AIAgent, "run_conversation", side_effect=AssertionError("Unexpected conversation")):
            managed.execute(frame, SimpleNamespace(send=send))
    except Stop:
        return
    raise AssertionError("Missing managed worker check")


if phase == "child":
    check_child()
    sys.exit(0)

from gateway.config import GatewayConfig
from gateway.session import SessionStore
from gateway.session_authority import initialize_session_authority
from gateway.session_authorities import owner_scope
from gateway.session_detached import running_key
from gateway.session_policy import policy_for_source, policy_turn_toolsets


class Client:
    """Hermes' ASGI handler on a private connected socket. No listener or credentials."""
    @classmethod
    async def open(cls, authority, identity):
        import socket
        import uvicorn
        from starlette.websockets import WebSocket
        from tui_gateway import ws
        from uvicorn.protocols.websockets.websockets_sansio_impl import WebSocketsSansIOProtocol
        from uvicorn.server import ServerState
        from websockets.asyncio.client import connect

        # Don't start service-wide watchers or orphan sweeps for a disposable owner.
        ws._start_backend_liveness = lambda: None
        ws.server._ensure_skin_watcher = lambda: None
        ws.server._ensure_lease_watcher = lambda: None

        self = cls()
        self.done = asyncio.get_running_loop().create_future()

        async def serve(scope, receive, send):
            scope["hermes.session_authority"] = authority
            try:
                await ws.handle_ws(WebSocket(scope, receive, send), auth_identity=identity)
            except BaseException as error:
                self.done.set_exception(error)
                raise
            self.done.set_result(None)

        config = uvicorn.Config(serve, interface="asgi3", lifespan="off", ws="websockets-sansio", log_config=None)
        config.load()
        left, right = socket.socketpair()
        await asyncio.get_running_loop().connect_accepted_socket(
            lambda: WebSocketsSansIOProtocol(config, ServerState(), {}), left)
        self.peer = await connect("ws://localhost/", sock=right, proxy=None, close_timeout=2)
        ready = json.loads(await self.peer.recv())["params"]
        assert ready["type"] == "gateway.ready" and ready["payload"]["session_authority"]
        return self

    async def dispatch(self, request):
        assert request["method"] in {"session.create", "session.resume", "prompt.receipt", "prompt.cancel"}
        await self.peer.send(json.dumps(dict(request, jsonrpc="2.0")))
        while True:
            reply = json.loads(await self.peer.recv())
            if reply.get("method") == "event":
                continue
            assert reply["id"] == request["id"]
            return reply

    async def close(self):
        await self.peer.close()
        await asyncio.wait_for(self.done, 4)


def resolver(authority, db, sid, key):
    """Construct a reviewed agent and pin its identity for the offline turn."""
    from threading import RLock
    from gateway.run import GatewayRunner
    from gateway.session_execution import GatewaySessionAgentMixin
    from gateway.session_policy import policy_scope
    from run_agent import AIAgent
    source = authority.sessions[sid].source
    runner = authority.runner
    policy = policy_for_source(runner, source)
    config = policy.config(authority, secrets=False)
    assert policy.safe_mode and policy.ignore_user_config and policy.ignore_rules
    assert not policy.yolo and not config.get("hooks") and not config.get("mcp_servers")
    enabled = policy_turn_toolsets(authority, policy, config, sid)
    assert enabled == []
    runner._agent_cache_lock = RLock()
    runner._agent_cache = {}
    runner.persistence = db
    # No background evictions, fallback accounts or idle compression.
    runner._running_agents = {}
    runner._cached_agent_for = GatewayRunner._cached_agent_for.__get__(runner)
    runner._resident_agent_for = GatewayRunner._resident_agent_for.__get__(runner)
    runner._enforce_agent_cache_cap = lambda: None
    runner._idle_compact_after_for_source = lambda source, config: 0
    runner._refresh_fallback_model = lambda: None
    for method in ("_extract_cache_busting_config", "_agent_config_signature",
                   "_init_cached_agent_for_turn", "_apply_fallback_chain_to_agent"):
        setattr(runner, method, getattr(GatewayRunner, method))
    turn = GatewaySessionAgentMixin()
    turn._runner = runner
    turn._ctx = SimpleNamespace(AIAgent=AIAgent, source=source, user_config=config,
                                enabled_toolsets=enabled, disabled_toolsets=None,
                                session_key=key, session_id=sid, _interrupt_depth=0,
                                interim_assistant_messages_enabled=False)
    route = {"model": policy.current_model(authority),
             "runtime": dict(provider=config["model"]["provider"], base_url="http://127.0.0.1:1/v1",
                             api_key="offline-only")}

    def select():
        from agent.runtime_cwd import resolve_agent_cwd, resolve_context_cwd, scope_terminal_cwd
        with policy_scope(policy, authority=authority):
            agent, reused = turn._resolve_turn_agent(route, policy.source, None, 1, None, {})
            # The installed resolver supplies cwd via a turn-scoped policy.
            cwd = resolve_agent_cwd()
            assert cwd == work == resolve_context_cwd() == Path(scope_terminal_cwd())
            assert agent.session_cwd is None or Path(agent.session_cwd) == work
            assert runner._resident_agent_for(key) is agent
            return agent, reused, inventory(agent, db, authority, cwd)

    class Replacement(Exception):
        pass

    def refuse(**kwargs):
        raise Replacement()

    def pinned():
        # An evicted agent must not be rebuilt behind the review's back.
        # Refuse construction, before a replacement can acquire any tools.
        turn._ctx.AIAgent = refuse
        return select()

    def check_turn(agent, reviewed):
        """Exercise the real turn runner up to a stubbed conversation boundary."""
        from gateway.hooks import HookRegistry
        from gateway.run_turn_runner import TurnRunner
        from gateway.turn_context import TurnContext
        from agent.runtime_cwd import resolve_agent_cwd
        from unittest.mock import patch
        runner._get_system_prompt_for_channel = lambda *args, **kwargs: ""
        runner._resolve_session_agent_runtime = lambda **kwargs: (route["model"], route["runtime"])
        runner._resolve_turn_agent_config = lambda message, model, runtime, **kwargs: dict(model=model, runtime=runtime)
        runner.hooks = HookRegistry()
        runner._consume_pending_turn_sidecar_notes = lambda key: []
        runner._reply_will_be_spoken = lambda source, kind: False
        runner._consume_pending_native_image_paths = lambda key: []
        runner._sync_session_model_from_agent = GatewayRunner._sync_session_model_from_agent.__get__(runner)

        def make_context():
            return TurnContext(source=source, session_key=key, session_id=sid, AIAgent=refuse,
                               user_config=config, enabled_toolsets=enabled, history=[], message="offline",
                               _hooks_ref=runner.hooks, mute_notification_reply=True)

        ctx = make_context()
        observed = []

        def offline_result(chosen, message, **kwargs):
            assert chosen is agent is ctx.agent_holder[0] is runner._resident_agent_for(key)
            assert inventory(chosen, db, authority, resolve_agent_cwd()) == reviewed
            observed.append(message)
            return {"final_response": "fixture", "messages": [], "completed": True}

        with patch.object(AIAgent, "run_conversation", offline_result):
            result = TurnRunner(runner, ctx).run_sync()
            assert result["final_response"] == "fixture" and not runner.hooks.loaded_hooks
            assert runner._resident_agent_for(key) is agent
            runner._agent_cache.clear()
            try:
                TurnRunner(runner, make_context()).run_sync()
            except Replacement:
                pass
            else:
                raise AssertionError("Turn did not refuse eviction")
        assert observed == ["offline"]

    return select, pinned, check_turn


def inventory(agent, db, authority, cwd):
    assert agent._session_db is agent.persistence is db and db.scope.profile_dir == home
    return observed_inventory(agent, authority.epoch, cwd)


def make_runner(store, db):
    runner = SimpleNamespace(session_store=store, _session_db=db, adapters={}, _draining=False,
                             _cached_agent_for=lambda route: None, _evict_cached_agent=lambda route: None,
                             _peek_session_state=lambda route: None)
    runner._adapter_for_source = lambda source: runner.adapters.get(source.platform)
    return runner


async def check_scheduler(authority, db, sid, identity):
    """Run the real FIFO. Refuse a process we cannot bind to the reviewed agent."""
    from unittest.mock import patch
    from gateway.session_authority import SessionRef
    from gateway.owner_identity import principal_subject
    from gateway import session_managed_worker as managed
    subject = principal_subject(identity)
    ref = SessionRef(authority.profile_id, sid)
    row, fresh = db.admissions.admit(epoch=authority.epoch, principal_id=subject,
                                     session_id=sid, request_id="scheduler", payload={"text": ""})
    assert fresh
    observed = []

    def stop_before_spawn(owner, claim, policy):
        assert owner is authority and policy == managed.managed_policy(owner, ref)
        assert policy.safe_mode and policy.ignore_user_config and policy.ignore_rules
        assert claim["principal_id"] == subject and claim["target_session_id"] == sid
        assert claim["owner_epoch"] == owner.epoch and claim["generation"] > 0
        # Synthetic reservation only, without an owner credential. The
        # test interpreter will fill its own PID before validating the frame.
        scope = dict(profile_id=owner.profile_id, session_id=sid, epoch=owner.epoch,
                     generation=claim["generation"], execution_id=claim["admission_id"],
                     pid=0, birth=0, secret="")
        frame = managed._bootstrap(owner, ref, claim, policy, scope)
        assert not frame["text"] and not frame["api_key"] and not frame["scope"]["secret"]
        del frame["api_key"], frame["scope"]["secret"]
        (root / "synthetic-turn").write_text(json.dumps(frame), encoding="utf-8")
        observed.append(claim["admission_id"])
        raise RuntimeError("Managed worker not yet reviewed")

    with owner_scope(authority), patch.object(managed, "_worker_launch", stop_before_spawn):
        authority._schedule(ref)
        await authority.sessions[sid].task
    result = db.admissions.find(principal_id=subject, session_id=sid, request_id="scheduler")
    assert result.status == "terminal" and result.outcome == "failed"
    assert observed == [row.admission_id]
    proof = dict(session_id=sid, execution_id=result.admission_id, generation=result.generation, epoch=authority.epoch)
    (root / "worker-claim").write_text(json.dumps(proof), encoding="utf-8")


async def check_ledger(authority, db, sid, identity):
    # Only this synthetic client can read its receipts. Never grant session:control.
    from gateway.owner_identity import principal_subject
    control = dict(identity, capabilities=["session:read", "session:submit"])
    subject = principal_subject(control)

    def seed(request_id, principal=subject):
        row, fresh = db.admissions.admit(epoch=authority.epoch, principal_id=principal,
                                         session_id=sid, request_id=request_id, payload={})
        assert fresh
        return row.admission_id

    def lookup(request_id):
        # The owner, not the peer, supplies this evidence after reconnect.
        row = db.admissions.find(principal_id=subject, session_id=sid, request_id=request_id)
        assert row is not None and not row.payload
        ref = dict(profile_id=str(db.scope.profile_dir), session_id=row.target_session_id)
        return dict(principal_id=row.principal_id, input_id=row.request_id,
                    turn=dict(ref=ref, authority_epoch=row.owner_epoch or authority.epoch,
                              admission_id=row.admission_id, sequence=row.seq,
                              execution_generation=row.generation))

    results = {"principal": subject}
    # Both responses were lost. No submit, cancel or retry is needed for lookup.
    seed("queued")
    seed("started")
    other = seed("queued", "unrelated-client")
    assert db.admissions.find(principal_id=subject, session_id=sid, request_id="missing") is None
    for label in ("queued", "started"):
        client = await Client.open(authority, control)
        try:
            denied = await client.dispatch({"id": 4, "method": "prompt.receipt",
                                            "params": {"session_id": sid, "admission_id": other}})
            assert "error" in denied and "result" not in denied
            entry = results[label + "_lookup"] = lookup(label)
            target = {"session_id": sid, "admission_id": entry["turn"]["admission_id"]}
            if label == "started":
                # Simulate a worker claiming the row between lookup and receipt.
                assert db.admissions.claim(epoch=authority.epoch, session_id=sid)
            before = await client.dispatch({"id": 5, "method": "prompt.receipt", "params": target})
            results[label] = before["result"]
            assert results[label]["status"] == label
            if label == "queued":
                cancel = await client.dispatch({"id": 6, "method": "prompt.cancel", "params": target})
                assert cancel["result"]["outcome"] == "cancelled"
            else:
                db.admissions.settle(epoch=authority.epoch, admission_id=target["admission_id"],
                                     generation=results[label]["execution_generation"], outcome="interrupted")
            await client.close()
            client = await Client.open(authority, control)
            after = await client.dispatch({"id": 7, "method": "prompt.receipt", "params": target})
            results[label + "_end"] = after["result"]
            results[label + "_target"] = target
            results[label + "_end_lookup"] = lookup(label)
        finally:
            await client.close()
    remaining = db.admissions.list(session_id=sid)
    assert len(remaining) == 1 and remaining[0].admission_id == other and remaining[0].status == "queued"
    db.admissions.cancel(epoch=authority.epoch, admission_id=other)
    # Leave one claimed turn behind. The replacement gets a fresh runner
    # with no connection, session or agent cache inherited from the old one.
    from persistence.core.errors import FenceStale
    lost = seed("lost-owner")
    row = db.admissions.claim(epoch=authority.epoch, session_id=sid)
    assert row.admission_id == lost and row.status == "started"
    results["lost-owner_lookup"] = lookup("lost-owner")
    runner = make_runner(authority.runner.session_store, db)
    replacement = await initialize_session_authority(runner, profile_id=str(home), instance_id="replacement")
    assert replacement.epoch > authority.epoch
    try:
        db.admissions.settle(epoch=authority.epoch, admission_id=lost,
                             generation=row.generation, outcome="interrupted")
    except FenceStale as error:
        assert error.reason == "stale_epoch"
    else:
        raise AssertionError("Old owner settled a claim after takeover")

    client = await Client.open(replacement, control)
    try:
        resume = await client.dispatch({"id": 8, "method": "session.resume", "params": {"session_id": sid}})
        assert resume["result"]["authority_epoch"] == replacement.epoch
        target = {"session_id": sid, "admission_id": lost}
        report = await client.dispatch({"id": 9, "method": "prompt.receipt", "params": target})
        receipt = results["lost-owner_end"] = report["result"]
        assert receipt["status"] == "unknown" and receipt["outcome"] is None
        assert receipt["authority_epoch"] == authority.epoch
        assert receipt["execution_generation"] == row.generation
        assert lookup("lost-owner") == results["lost-owner_lookup"]
        pending = db.admissions.list(session_id=sid)
        assert len(pending) == 1 and pending[0].admission_id == lost and pending[0].status == "unknown"
    finally:
        await client.close()
    return results


async def receipt(authority, identity, sid, expected_id):
    client = await Client.open(authority, identity)
    try:
        if phase == "recover":
            reply = await client.dispatch({"id": 20, "method": "session.resume", "params": {"session_id": sid}})
            assert reply["result"]["authority_epoch"] == authority.epoch
        target = {"session_id": sid, "admission_id": expected_id}
        reply = await client.dispatch({"id": 21, "method": "prompt.receipt", "params": target})
        return reply["result"]
    finally:
        await client.close()


async def owner_loss(authority, db, identity, sid):
    """A real interpreter exit between a committed claim and settlement."""
    from gateway.owner_identity import principal_subject
    actor = dict(identity, capabilities=["session:read", "session:submit"])
    key = dict(principal_id=principal_subject(actor), session_id=sid, request_id="owner-crash")
    if phase == "crash":
        created, fresh = db.admissions.admit(epoch=authority.epoch, payload={}, **key)
        assert fresh
        claim = db.admissions.claim(epoch=authority.epoch, session_id=sid)
        assert claim.admission_id == created.admission_id and claim.status == "started"
        follower, fresh = db.admissions.admit(epoch=authority.epoch, payload={}, principal_id=key["principal_id"],
                                              session_id=sid, request_id="follower")
        assert fresh and follower.status == "queued"
        (root / "queued-id").write_text(follower.admission_id, encoding="utf-8")
        before = await receipt(authority, actor, sid, claim.admission_id)
        assert before["status"] == "started" and before["execution_generation"] == claim.generation
        (root / "before-crash").write_text(json.dumps(before), encoding="utf-8")
        # Deliberately bypass store cleanup, shutdown callbacks and finally.
        os._exit(73)
    before = json.loads((root / "before-crash").read_text(encoding="utf-8"))
    assert authority.epoch > before["authority_epoch"]
    row = db.admissions.find(**key)
    assert row.admission_id == before["admission_id"] and row.status == "unknown"
    assert row.owner_epoch == before["authority_epoch"] and row.generation == before["execution_generation"]
    after = await receipt(authority, actor, sid, row.admission_id)
    assert after["status"] == "unknown" and after["outcome"] is None
    pending = db.admissions.list(session_id=sid)
    assert len(pending) == 2 and pending[0].admission_id == row.admission_id
    assert pending[1].admission_id == (root / "queued-id").read_text(encoding="utf-8")
    assert pending[1].status == "queued" and pending[1].generation is None
    from persistence.core.errors import UnknownExecution
    try:
        db.admissions.claim(epoch=authority.epoch, session_id=sid)
    except UnknownExecution as error:
        assert error.reason == "unknown_execution"
    else:
        raise AssertionError("The owner allowed a claim behind an uncertain execution")
    assert db.admissions.get(admission_id=pending[1].admission_id).status == "queued"
    (root / "after-crash").write_text(json.dumps(after), encoding="utf-8")


async def run():
    store = SessionStore(home / "sessions", GatewayConfig())
    db = store.persistence
    assert db.scope.profile_dir == home
    runner = make_runner(store, db)
    agent = None
    owner = None
    try:
        authority = await initialize_session_authority(runner, profile_id=str(home), instance_id=f"mandoor-{phase}")
        identity = {"user_id": "offline-test", "capabilities": ["session:create", "session:read", "session:control"]}
        if phase == "recover":
            before = json.loads((root / "before-crash").read_text(encoding="utf-8"))
            await owner_loss(authority, db, identity, before["ref"]["session_id"])
            return
        owner = await Client.open(authority, identity)
        assert params["cwd"] == str(work)
        reply = await owner.dispatch({"id": 1, "method": "session.create", "params": params})
        assert "result" in reply, "Hermes refused the synthetic session"
        created = reply["result"]
        sid = created["session_id"]
        assert db.sessions.get(created["stored_session_id"]) is not None
        assert (home / "state.db").is_file()
        # This actor cannot submit a prompt. Neither a missing turn nor
        # an RPC error may be taken as confirmation of a cancellation.
        target = {"session_id": sid, "admission_id": "no-such-turn"}
        for method in ("prompt.receipt", "prompt.cancel"):
            denied = await owner.dispatch({"id": method, "method": method, "params": target})
            assert "error" in denied and "result" not in denied

        await owner.close()
        if phase == "crash":
            owner = None
            await owner_loss(authority, db, identity, sid)
            raise AssertionError("Owner unexpectedly survived")
        owner = await Client.open(authority, identity)
        result = await owner.dispatch({"id": 2, "method": "session.resume", "params": {"session_id": sid}})
        resumed = result["result"]
        assert resumed["session_id"] == sid
        assert resumed["stored_session_id"] == created["stored_session_id"]
        assert resumed["authority_epoch"] == created["authority_epoch"]
        assert sid == created["stored_session_id"]
        await owner.close()
        key = running_key(runner, authority.sessions[sid].route, sid)
        with owner_scope(authority):
            select, pinned, check_turn = resolver(authority, db, sid, key)
            agent, reused, direct = select()
            assert not reused
        owner = await Client.open(authority, identity)
        report = await owner.dispatch({"id": 3, "method": "session.resume", "params": {"session_id": sid}})
        with owner_scope(authority):
            chosen, reused, checked = pinned()
            assert chosen is agent and reused and checked == direct
            await asyncio.to_thread(check_turn, agent, direct)
        await owner.close()
        owner = None
        agent.close()
        agent = None
        await check_scheduler(authority, db, sid, identity)
        ledger = await check_ledger(authority, db, sid, identity)
        assert not list(work.iterdir())
        snapshots = {"created": created, "resumed": resumed, "loaded": report["result"],
                     "inventory": direct, "ledger": ledger}
        for name, snapshot in snapshots.items():
            # Never print the inventory or transcript to the build log.
            (root / name).write_text(json.dumps(snapshot), encoding="utf-8")
    finally:
        if owner is not None:
            await owner.close()
        if agent is not None:
            agent.close()
        store.close_all_db_handles()


asyncio.run(asyncio.wait_for(run(), timeout=25))
