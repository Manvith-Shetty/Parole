pragma solidity ^0.8.20;

import "./ParoleTree.sol";
import "../src/ParoleHook.sol";

interface HookDemoVm {
    struct Log {
        bytes32[] topics;
        bytes data;
        address emitter;
    }

    function envOr(string calldata, address) external view returns (address);
    function envOr(string calldata, uint256) external view returns (uint256);
    function envOr(string calldata, string calldata) external view returns (string memory);
    function startBroadcast() external;
    function stopBroadcast() external;
    function prank(address) external;
    function recordLogs() external;
    function getRecordedLogs() external returns (Log[] memory);
    function snapshotState() external returns (uint256);
    function revertToState(uint256) external returns (bool);
    function toString(address) external pure returns (string memory);
    function toString(bytes calldata) external pure returns (string memory);
    function toString(uint256) external pure returns (string memory);
}

interface IErc20Demo {
    function balanceOf(address) external view returns (uint256);
    function transfer(address, uint256) external returns (bool);
}

struct HookDemoSingle {
    PoolKey poolKey;
    bool zeroForOne;
    uint128 amountIn;
    uint128 amountOutMinimum;
    uint256 minHopPriceX36;
    bytes hookData;
}

struct HookDemoSingleLegacy {
    PoolKey poolKey;
    bool zeroForOne;
    uint128 amountIn;
    uint128 amountOutMinimum;
    bytes hookData;
}

contract HookDemo is ParoleTree {
    HookDemoVm internal constant vm = HookDemoVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    address internal constant CONSOLE = 0x000000000000000000636F6e736F6c652e6c6f67;
    address internal constant FOUNDRY_DEFAULT_SENDER = 0x1804c8AB1F12E6bbf3894d4083f33e07309d1f38;
    address internal constant SEPOLIA_LEGACY_ROUTER = 0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b;
    bytes32 internal constant MANDATE_HELD = keccak256("MandateHeld(bytes32,address,uint256)");
    string internal constant SUB_NAME = "sub.agent.root";

    struct Ctx {
        Net n;
        ParoleHook hook;
        ParoleAccount account;
        ParoleLedger ledger;
        IEnsPermissionedResolver resolver;
        address router;
        bool legacy;
        PoolKey key;
        bytes32 id;
        uint256 amountIn;
        uint256 deadline;
    }

    function run() external {
        require(msg.sender != FOUNDRY_DEFAULT_SENDER, "HookDemo: pass --sender <root wallet> with --account, --ledger or --unlocked");
        string memory step = vm.envOr("STEP", string(""));
        bytes32 s = keccak256(bytes(step));
        Ctx memory c = _ctx();
        if (s == keccak256("fund")) _fund(c);
        else if (s == keccak256("swap")) _swapStep(c);
        else if (s == keccak256("quarantine")) _quarantine(c);
        else if (s == keccak256("refused")) _refused(c);
        else if (s == keccak256("clear")) _clear(c);
        else revert("HookDemo: set STEP to fund, swap, quarantine, refused or clear");
    }

    function _ctx() internal view returns (Ctx memory c) {
        c.n = _net();
        c.hook = ParoleHook(vm.envOr("HOOK", address(0)));
        c.account = ParoleAccount(vm.envOr("PAROLE_ACCOUNT", address(0)));
        require(address(c.hook).code.length != 0, "HookDemo: HOOK has no code");
        require(address(c.account).code.length != 0, "HookDemo: PAROLE_ACCOUNT has no code");
        address pm = vm.envOr("POOL_MANAGER", c.n.mainnet ? V4Hooks.MAINNET_POOL_MANAGER : V4Hooks.SEPOLIA_POOL_MANAGER);
        require(c.hook.POOL_MANAGER() == pm, "HookDemo: HOOK is bound to a different PoolManager");
        c.ledger = c.account.LEDGER();
        require(address(c.hook.LEDGER()) == address(c.ledger), "HookDemo: HOOK and PAROLE_ACCOUNT use different ledgers");
        c.resolver = IEnsPermissionedResolver(vm.envOr("SUB_RESOLVER", _subResolver(c.ledger)));
        require(address(c.resolver) != address(0), "HookDemo: no resolver for sub.agent.root, set SUB_RESOLVER");
        c.router = vm.envOr("ROUTER", c.n.router);
        string memory layout = vm.envOr("V4_LAYOUT", string(c.router == SEPOLIA_LEGACY_ROUTER ? "legacy" : "hop"));
        c.legacy = keccak256(bytes(layout)) == keccak256("legacy");
        c.key = PoolKey(
            c.n.usdc,
            c.n.weth,
            uint24(vm.envOr("POOL_FEE", uint256(500))),
            int24(int256(vm.envOr("POOL_TICK_SPACING", uint256(10)))),
            address(c.hook)
        );
        c.id = V4Hooks.poolId(c.key);
        c.amountIn = vm.envOr("AMOUNT_IN", c.n.mainnet ? uint256(1_000_000) : uint256(6_000_000));
        c.deadline = block.timestamp + vm.envOr("DEADLINE_SECS", uint256(3600));
    }

    function _subResolver(ParoleLedger ledger) internal view returns (address) {
        IParoleRegistry top = ledger.TOP_REGISTRY();
        address rootReg = top.getSubregistry("root");
        if (rootReg == address(0)) return address(0);
        address agentReg = IParoleRegistry(rootReg).getSubregistry("agent");
        if (agentReg == address(0)) return address(0);
        return IParoleRegistry(agentReg).getResolver("sub");
    }

    function _fund(Ctx memory c) internal {
        uint256 amount = vm.envOr("FUND_USDC", c.amountIn * 2);
        _show("Trader ParoleAccount", address(c.account));
        _num("USDC in the account before", _bal(c.n.usdc, address(c.account)));
        require(_bal(c.n.usdc, msg.sender) >= amount, "HookDemo: the sender holds less USDC than FUND_USDC");
        vm.startBroadcast();
        require(IErc20Demo(c.n.usdc).transfer(address(c.account), amount), "HookDemo: USDC transfer failed");
        vm.stopBroadcast();
        _num("USDC sent from the root wallet", amount);
        _num("USDC in the account after", _bal(c.n.usdc, address(c.account)));
    }

    function _swapStep(Ctx memory c) internal {
        _header(c);
        require(c.account.agent() == msg.sender, "HookDemo: --sender is not the trader on PAROLE_ACCOUNT");
        require(_bal(c.n.usdc, address(c.account)) >= c.amountIn, "HookDemo: PAROLE_ACCOUNT holds less USDC than AMOUNT_IN, run STEP=fund");
        _verdict(c);

        (bool ok, bytes memory ret) = _simulate(c, msg.sender);
        if (!ok) {
            _explain(ret);
            revert("HookDemo: the swap would revert, nothing broadcast");
        }
        uint256 quoted = abi.decode(ret, (uint256));
        uint256 minOut = vm.envOr("MIN_OUT", quoted * (10_000 - vm.envOr("SLIPPAGE_BPS", uint256(100))) / 10_000);
        if (minOut == 0) minOut = 1;
        _num("Simulated WETH out (wei)", quoted);
        _price(c, quoted);
        _num("minOut (wei)", minOut);

        uint256 wethBefore = _bal(c.n.weth, address(c.account));
        vm.recordLogs();
        vm.startBroadcast();
        uint256 received = c.account.swap(c.router, c.n.usdc, c.n.weth, c.amountIn, minOut, _routerCall(c, minOut));
        vm.stopBroadcast();
        (uint256 held, uint256 value) = _mandateHeld(c, vm.getRecordedLogs());
        _num("WETH received (wei)", received);
        _num("WETH in the account (wei)", _bal(c.n.weth, address(c.account)));
        require(_bal(c.n.weth, address(c.account)) - wethBefore == received, "HookDemo: WETH balance mismatch");
        require(held == 1, "HookDemo: no MandateHeld from the hook");
        _num("MandateHeld emitted by the hook, value (USDC units)", value);
        _num("Spent so far on sub.agent.root (USDC units)", _subSpent(c));
    }

    function _quarantine(Ctx memory c) internal {
        string memory reason = vm.envOr("REASON", string("demo:root-watcher"));
        require(bytes(reason).length != 0 && keccak256(bytes(reason)) != keccak256("0"), "HookDemo: REASON must not be empty or 0");
        _setQuarantined(c, reason);
        _verdict(c);
    }

    function _clear(Ctx memory c) internal {
        _setQuarantined(c, "0");
        _verdict(c);
        address agent = c.account.agent();
        if (agent != msg.sender) {
            _log("Skipped the simulated swap: --sender is not the trader (agent) on PAROLE_ACCOUNT");
            _show("  agent on the account", agent);
            return;
        }
        uint256 held = _bal(c.n.usdc, address(c.account));
        if (held < c.amountIn) {
            _log("Skipped the simulated swap: PAROLE_ACCOUNT holds less USDC than AMOUNT_IN, run STEP=fund first");
            _num("  USDC in the account", held);
            _num("  AMOUNT_IN", c.amountIn);
            return;
        }
        (bool ok, bytes memory ret) = _simulate(c, agent);
        if (ok) {
            _log("Simulated swap after clearing: passes the hook again");
            _price(c, abi.decode(ret, (uint256)));
            return;
        }
        _explain(ret);
        if (_hookError(ret)) _log("Simulated swap after clearing: the hook still refuses it");
        else if (ret.length >= 4 && bytes4(ret) == ParoleAccount.RouterFailed.selector) _log("Simulated swap after clearing: the router call reverted (see above)");
        else _log("Simulated swap after clearing: the hook let it through, ParoleAccount stopped it after the swap (see above)");
    }

    function _simulate(Ctx memory c, address who) internal returns (bool ok, bytes memory ret) {
        uint256 snap = vm.snapshotState();
        vm.prank(who);
        (ok, ret) = address(c.account).call(_accountCall(c, 1));
        vm.revertToState(snap);
    }

    function _hookError(bytes memory ret) internal pure returns (bool) {
        return _find(ret, ParoleHook.AgentQuarantined.selector) != type(uint256).max
            || _find(ret, ParoleHook.OverMandate.selector) != type(uint256).max
            || _find(ret, ParoleHook.AgentsOnlyPool.selector) != type(uint256).max
            || _find(ret, ParoleHook.UnpricedTrade.selector) != type(uint256).max;
    }

    function _price(Ctx memory c, uint256 wethOut) internal view {
        if (wethOut == 0) return;
        _num("Effective price (USDC units per 1 WETH)", c.amountIn * 1e18 / wethOut);
        (bool known, uint256 value) = c.account.valueOf(c.n.weth, wethOut);
        if (!known) {
            _log("No WETH price feed on this chain: ParoleAccount's loss check is off, check the price above");
            return;
        }
        _num("Oracle value of the WETH out (USDC units)", value);
        _num("Loss against the oracle (bps)", value >= c.amountIn ? 0 : (c.amountIn - value) * 10_000 / c.amountIn);
        _num("Max loss allowed by ParoleAccount (bps)", uint256(c.account.maxLossBps()));
    }

    function _setQuarantined(Ctx memory c, string memory value) internal {
        bytes memory dns = EnsText.encode(SUB_NAME);
        _show("Resolver sub.agent.root", address(c.resolver));
        _say("quarantined before", EnsText.read(address(c.resolver), dns, "quarantined"));
        vm.startBroadcast();
        c.resolver.setText(dns, "quarantined", value);
        vm.stopBroadcast();
        _say("quarantined now", EnsText.read(address(c.resolver), dns, "quarantined"));
    }

    function _refused(Ctx memory c) internal {
        _header(c);
        address agent = c.account.agent();
        bytes memory dns = EnsText.encode(SUB_NAME);
        _say("quarantined", EnsText.read(address(c.resolver), dns, "quarantined"));
        _say("quarantineSwapMaxPerCall", EnsText.read(address(c.resolver), dns, "quarantineSwapMaxPerCall"));
        ParoleLedger.Reason reason = _verdict(c);
        require(reason == ParoleLedger.Reason.Quarantined, "HookDemo: the ledger does not refuse this amount as Quarantined, run STEP=quarantine or raise AMOUNT_IN");

        bytes memory call_ = _accountCall(c, 1);
        (bool ok, bytes memory ret) = _simulate(c, agent);
        require(!ok, "HookDemo: the swap went through, it was not refused");
        _explain(ret);
        uint256 at = _find(ret, ParoleHook.AgentQuarantined.selector);
        require(at != type(uint256).max, "HookDemo: refused, but not with AgentQuarantined");
        _log("Reproduce the eth_call (reverts with RouterFailed wrapping AgentQuarantined; valid until the deadline):");
        _log(
            string.concat(
                "cast call ", vm.toString(address(c.account)), " ", vm.toString(call_), " --from ", vm.toString(agent),
                " --rpc-url $ETH_RPC_URL"
            )
        );
        _num("Deadline (unix)", c.deadline);
        _log("Decode the hook's error carried inside that revert:");
        _log(
            string.concat(
                "cast decode-error ", vm.toString(_inner(ret, at)), " --sig \"AgentQuarantined(address,string,string)\""
            )
        );
    }

    function _inner(bytes memory data, uint256 at) internal pure returns (bytes memory out) {
        uint256 len = data.length - at;
        if (at >= 32) {
            uint256 word;
            assembly ("memory-safe") {
                word := mload(add(data, at))
            }
            if (word >= 4 && word <= len) len = word;
        }
        out = new bytes(len);
        for (uint256 i = 0; i < len; i++) {
            out[i] = data[at + i];
        }
    }

    function _accountCall(Ctx memory c, uint256 minOut) internal pure returns (bytes memory) {
        return abi.encodeCall(ParoleAccount.swap, (c.router, c.n.usdc, c.n.weth, c.amountIn, minOut, _routerCall(c, minOut)));
    }

    function _routerCall(Ctx memory c, uint256 minOut) internal pure returns (bytes memory) {
        bytes[] memory params = new bytes[](3);
        params[0] = c.legacy
            ? abi.encode(HookDemoSingleLegacy(c.key, true, uint128(c.amountIn), uint128(minOut), ""))
            : abi.encode(HookDemoSingle(c.key, true, uint128(c.amountIn), uint128(minOut), 0, ""));
        params[1] = abi.encode(c.n.usdc, c.amountIn);
        params[2] = abi.encode(c.n.weth, minOut);
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(abi.encodePacked(uint8(0x06), uint8(0x0c), uint8(0x0f)), params);
        return abi.encodeWithSignature("execute(bytes,bytes[],uint256)", hex"10", inputs, c.deadline);
    }

    function _header(Ctx memory c) internal view {
        _show("ParoleHook", address(c.hook));
        _show("Trader ParoleAccount", address(c.account));
        _show("Trader (agent on the account)", c.account.agent());
        _show("Universal Router", c.router);
        _say("V4 swap layout", c.legacy ? "legacy" : "hop");
        _word("Pool id", c.id);
        ParoleHook.Policy policy = c.hook.policyOf(c.id);
        require(policy != ParoleHook.Policy.Unset, "HookDemo: pool not registered on HOOK, check POOL_FEE and POOL_TICK_SPACING");
        _say("Pool policy", policy == ParoleHook.Policy.Open ? "Open" : "AgentsOnly");
        require(c.hook.trustedRouter(c.router), "HookDemo: ROUTER is not trusted by HOOK");
        _num("AMOUNT_IN (USDC units)", c.amountIn);
        _num("USDC in the account", _bal(c.n.usdc, address(c.account)));
    }

    function _verdict(Ctx memory c) internal view returns (ParoleLedger.Reason reason) {
        string memory blocker;
        string memory detail;
        (reason, blocker, detail) = c.ledger.check(address(c.account), c.amountIn, c.n.usdc, c.n.weth);
        _say("Ledger check for AMOUNT_IN", _reasonName(reason));
        if (reason != ParoleLedger.Reason.Ok) {
            _say("  blocker", blocker);
            _say("  detail", detail);
        }
    }

    function _explain(bytes memory ret) internal view {
        _say("Revert data", vm.toString(ret));
        if (ret.length >= 4 && bytes4(ret) == ParoleAccount.RouterFailed.selector) _log("  ParoleAccount.RouterFailed: the router call reverted");
        if (_find(ret, IV4Hooks.beforeSwap.selector) != type(uint256).max) _log("  PoolManager wrapped a revert from the hook's beforeSwap");
        uint256 at = _find(ret, ParoleHook.AgentQuarantined.selector);
        if (at != type(uint256).max) {
            (address who, string memory blocker, string memory detail) = abi.decode(_from(ret, at + 4), (address, string, string));
            _log("  ParoleHook.AgentQuarantined(account, blocker, detail)");
            _show("    account", who);
            _say("    blocker", blocker);
            _say("    detail", detail);
            return;
        }
        at = _find(ret, ParoleHook.OverMandate.selector);
        if (at != type(uint256).max) {
            (address who, ParoleLedger.Reason r, string memory blocker, string memory detail) =
                abi.decode(_from(ret, at + 4), (address, ParoleLedger.Reason, string, string));
            _log("  ParoleHook.OverMandate(account, reason, blocker, detail)");
            _show("    account", who);
            _say("    reason", _reasonName(r));
            _say("    blocker", blocker);
            _say("    detail", detail);
            return;
        }
        if (_find(ret, ParoleHook.AgentsOnlyPool.selector) != type(uint256).max) _log("  ParoleHook.AgentsOnlyPool");
        if (_find(ret, ParoleHook.UnpricedTrade.selector) != type(uint256).max) _log("  ParoleHook.UnpricedTrade");
        if (_find(ret, ParoleLedger.Refused.selector) != type(uint256).max) _log("  ParoleLedger.Refused");
        at = _find(ret, ParoleAccount.LossTooHigh.selector);
        if (at != type(uint256).max) {
            (uint256 valueIn, uint256 valueOut) = abi.decode(_from(ret, at + 4), (uint256, uint256));
            _log("  ParoleAccount.LossTooHigh: the pool price is too far from Chainlink, seed more liquidity");
            _num("    value in (USDC units)", valueIn);
            _num("    value out (USDC units)", valueOut);
        }
        if (_find(ret, ParoleAccount.ReceivedTooLittle.selector) != type(uint256).max) _log("  ParoleAccount.ReceivedTooLittle");
    }

    function _mandateHeld(Ctx memory c, HookDemoVm.Log[] memory logs) internal pure returns (uint256 count, uint256 value) {
        for (uint256 i = 0; i < logs.length; i++) {
            HookDemoVm.Log memory l = logs[i];
            if (l.emitter != address(c.hook) || l.topics.length != 3 || l.topics[0] != MANDATE_HELD) continue;
            if (l.topics[1] != c.id || l.topics[2] != bytes32(uint256(uint160(address(c.account))))) continue;
            count++;
            value = abi.decode(l.data, (uint256));
        }
    }

    function _subSpent(Ctx memory c) internal view returns (uint256) {
        bytes32 node = bytes32(0);
        node = keccak256(abi.encode(node, keccak256("root")));
        node = keccak256(abi.encode(node, keccak256("agent")));
        node = keccak256(abi.encode(node, keccak256("sub")));
        return c.ledger.spent(node);
    }

    function _reasonName(ParoleLedger.Reason r) internal pure returns (string memory) {
        if (r == ParoleLedger.Reason.Ok) return "Ok";
        if (r == ParoleLedger.Reason.NameMissing) return "NameMissing";
        if (r == ParoleLedger.Reason.Expired) return "Expired";
        if (r == ParoleLedger.Reason.Quarantined) return "Quarantined";
        if (r == ParoleLedger.Reason.ServiceNotAllowed) return "ServiceNotAllowed";
        if (r == ParoleLedger.Reason.AssetNotAllowed) return "AssetNotAllowed";
        if (r == ParoleLedger.Reason.BadRecord) return "BadRecord";
        if (r == ParoleLedger.Reason.OverMaxPerCall) return "OverMaxPerCall";
        return "OverBudget";
    }

    function _find(bytes memory data, bytes4 sel) internal pure returns (uint256) {
        for (uint256 i = 0; i + 4 <= data.length; i++) {
            if (data[i] == sel[0] && data[i + 1] == sel[1] && data[i + 2] == sel[2] && data[i + 3] == sel[3]) return i;
        }
        return type(uint256).max;
    }

    function _from(bytes memory data, uint256 start) internal pure returns (bytes memory out) {
        out = new bytes(data.length - start);
        for (uint256 i = 0; i < out.length; i++) {
            out[i] = data[start + i];
        }
    }

    function _bal(address token, address who) internal view returns (uint256) {
        return IErc20Demo(token).balanceOf(who);
    }

    function _log(string memory what) internal view {
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string)", what));
        ok;
    }

    function _say(string memory what, string memory v) internal view {
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,string)", what, v));
        ok;
    }

    function _show(string memory what, address at) internal view {
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,address)", what, at));
        ok;
    }

    function _num(string memory what, uint256 v) internal view {
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,uint256)", what, v));
        ok;
    }

    function _word(string memory what, bytes32 w) internal view {
        _say(what, vm.toString(abi.encodePacked(w)));
    }
}
