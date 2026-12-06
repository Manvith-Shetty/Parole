pragma solidity ^0.8.20;

import "../script/ParoleTree.sol";
import "../script/HookMiner.sol";
import "../script/HookLiquidity.sol";
import "../src/ParoleHook.sol";

interface HookForkVm {
    struct Log {
        bytes32[] topics;
        bytes data;
        address emitter;
    }

    function skip(bool) external;
    function recordLogs() external;
    function getRecordedLogs() external returns (Log[] memory);
    function prank(address) external;
    function startPrank(address) external;
    function stopPrank() external;
    function deal(address, uint256) external;
}

interface IErc20H {
    function balanceOf(address) external view returns (uint256);
    function transfer(address, uint256) external returns (bool);
    function approve(address, uint256) external returns (bool);
}

interface IWethH {
    function deposit() external payable;
}

interface IPermit2H {
    function approve(address token, address spender, uint160 amount, uint48 expiration) external;
}

interface IErc721H {
    function ownerOf(uint256) external view returns (address);
}

interface IFeedH {
    function decimals() external view returns (uint8);
    function latestRoundData() external view returns (uint80, int256, uint256, uint256, uint80);
}

struct ExactInputSingleH {
    PoolKey poolKey;
    bool zeroForOne;
    uint128 amountIn;
    uint128 amountOutMinimum;
    uint256 minHopPriceX36;
    bytes hookData;
}

contract ParoleHookForkTest is ParoleTree {
    HookForkVm internal constant vm = HookForkVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    address internal constant CONSOLE = 0x000000000000000000636F6e736F6c652e6c6f67;

    address internal constant TRADER = address(0xA9E47);
    address internal constant FIXER = address(0xF1C5);
    address internal constant WATCHER = address(0x7A1E7);
    address internal constant SIGNER = address(0x516E);
    address internal constant STRANGER = address(0x5791A4E);
    address internal constant USDC_WHALE = 0x37305B1cD40574E4C5Ce33f8e8306Be057fD7341;
    int256 internal constant LIQUIDITY = 1e14;

    Net internal n;
    Policy internal p;
    Tree internal t;
    bool internal live;
    IV4PoolManager internal pm;
    ParoleHook internal hook;
    uint160 internal sqrtPrice;
    PoolKey internal openKey;
    PoolKey internal agentsKey;
    PoolKey internal plainKey;

    function onERC1155Received(address, address, uint256, uint256, bytes calldata) external pure returns (bytes4) {
        return 0xf23a6e61;
    }

    function onERC1155BatchReceived(address, address, uint256[] calldata, uint256[] calldata, bytes calldata)
        external
        pure
        returns (bytes4)
    {
        return 0xbc197c81;
    }

    receive() external payable {}

    function setUp() public {
        if (block.chainid != 1) return;
        live = true;
        n = _net();
        p = _policy(true);
        Actors memory a = Actors(address(this), WATCHER, TRADER, FIXER, SIGNER, SIGNER, SIGNER);
        t = _build(n, p, a, keccak256("hook-fork-test"));
        _fundUsdc(address(t.traderAccount), 50_000_000);

        pm = IV4PoolManager(V4Hooks.MAINNET_POOL_MANAGER);
        hook = _deployHook();
        sqrtPrice = _chainlinkSqrtPrice();

        openKey = PoolKey(n.usdc, n.weth, 500, 10, address(hook));
        agentsKey = PoolKey(n.usdc, n.weth, 3000, 60, address(hook));
        plainKey = PoolKey(n.usdc, n.weth, 501, 10, address(0));
        hook.setPolicy(openKey, ParoleHook.Policy.Open);
        hook.setPolicy(agentsKey, ParoleHook.Policy.AgentsOnly);

        _fundUsdc(address(this), 30_000e6);
        vm.deal(address(this), 100 ether);
        IWethH(n.weth).deposit{value: 30 ether}();
        _openPool(openKey);
        _openPool(agentsKey);
        _openPool(plainKey);
    }

    function _deployHook() internal returns (ParoleHook) {
        address[] memory routers = new address[](1);
        routers[0] = n.router;
        bytes memory initCode =
            abi.encodePacked(type(ParoleHook).creationCode, abi.encode(address(pm), t.ledger, address(this), routers));
        uint160 flags = V4Hooks.BEFORE_INITIALIZE_FLAG | V4Hooks.BEFORE_SWAP_FLAG;
        (bytes32 salt, address at) = HookMiner.find(HookMiner.CREATE2_DEPLOYER, flags, keccak256(initCode), 0, 2_000_000);
        return ParoleHook(HookMiner.deploy(salt, initCode, at));
    }

    function _chainlinkSqrtPrice() internal view returns (uint160) {
        require(n.usdc < n.weth, "USDC must be currency0");
        (, int256 answer,,,) = IFeedH(n.wethFeed).latestRoundData();
        uint8 fd = IFeedH(n.wethFeed).decimals();
        return HookMiner.sqrtPriceX96(10 ** (18 + uint256(fd) - 6), uint256(answer));
    }

    function _fundUsdc(address to, uint256 amount) internal {
        vm.prank(USDC_WHALE);
        require(IErc20H(n.usdc).transfer(to, amount), "fund");
    }

    function _openPool(PoolKey memory key) internal {
        pm.initialize(key, sqrtPrice);
        int24 lo = -887272 - (-887272 % key.tickSpacing);
        pm.unlock(abi.encode(key, lo, -lo, LIQUIDITY));
    }

    function unlockCallback(bytes calldata data) external returns (bytes memory) {
        require(msg.sender == address(pm), "not the pool manager");
        (PoolKey memory key, int24 lo, int24 hi, int256 liquidity) = abi.decode(data, (PoolKey, int24, int24, int256));
        (int256 delta,) = pm.modifyLiquidity(key, ModifyLiquidityParams(lo, hi, liquidity, bytes32(0)), "");
        _pay(key.currency0, V4Hooks.amount0(delta));
        _pay(key.currency1, V4Hooks.amount1(delta));
        return "";
    }

    function _pay(address currency, int128 delta) internal {
        if (delta >= 0) return;
        pm.sync(currency);
        require(IErc20H(currency).transfer(address(pm), uint256(uint128(-delta))), "pay");
        pm.settle();
    }

    function _v4Call(PoolKey memory key, bool zeroForOne, uint256 amountIn) internal view returns (bytes memory) {
        (address tokenIn, address tokenOut) = zeroForOne ? (key.currency0, key.currency1) : (key.currency1, key.currency0);
        bytes[] memory params = new bytes[](3);
        params[0] = abi.encode(ExactInputSingleH(key, zeroForOne, uint128(amountIn), 1, 0, ""));
        params[1] = abi.encode(tokenIn, amountIn);
        params[2] = abi.encode(tokenOut, uint256(1));
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(abi.encodePacked(uint8(0x06), uint8(0x0c), uint8(0x0f)), params);
        return abi.encodeWithSignature("execute(bytes,bytes[],uint256)", hex"10", inputs, block.timestamp + 600);
    }

    function _proxyCall(PoolKey memory key, uint256 amountIn) internal view returns (bytes memory) {
        bytes[] memory params = new bytes[](3);
        params[0] = abi.encode(ExactInputSingleH(key, true, uint128(amountIn), 1, 0, ""));
        params[1] = abi.encode(n.usdc, amountIn, false);
        params[2] = abi.encode(n.weth, address(t.traderAccount), uint256(0));
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(abi.encodePacked(uint8(0x06), uint8(0x0b), uint8(0x0e)), params);
        return abi.encodeWithSignature(
            "execute(address,address,uint256,bytes,bytes[],uint256)",
            n.router, n.usdc, amountIn, hex"10", inputs, block.timestamp + 600
        );
    }

    function _agentCall(address target, address tokenIn, address tokenOut, uint256 amountIn, bytes memory routed)
        internal
        returns (bool ok, bytes memory ret, uint256 used)
    {
        bytes memory call_ = abi.encodeCall(ParoleAccount.swap, (target, tokenIn, tokenOut, amountIn, 1, routed));
        vm.prank(TRADER);
        uint256 g = gasleft();
        (ok, ret) = address(t.traderAccount).call(call_);
        used = g - gasleft();
    }

    function _agentSwap(PoolKey memory key, uint256 amountIn) internal returns (bool ok, bytes memory ret, uint256 used) {
        return _agentCall(n.router, n.usdc, n.weth, amountIn, _v4Call(key, true, amountIn));
    }

    function _agentSell(PoolKey memory key, uint256 amountIn) internal returns (bool ok, bytes memory ret, uint256 used) {
        return _agentCall(n.router, n.weth, n.usdc, amountIn, _v4Call(key, false, amountIn));
    }

    function _strangerSwap(PoolKey memory key, uint256 amountIn) internal returns (bool ok, bytes memory ret, uint256 used) {
        _fundUsdc(STRANGER, amountIn);
        bytes memory call_ = _v4Call(key, true, amountIn);
        vm.startPrank(STRANGER);
        require(IErc20H(n.usdc).approve(n.permit2, type(uint256).max), "approve");
        IPermit2H(n.permit2).approve(n.usdc, n.router, uint160(amountIn), uint48(block.timestamp + 1 hours));
        uint256 g = gasleft();
        (ok, ret) = n.router.call(call_);
        used = g - gasleft();
        vm.stopPrank();
    }

    function _rootSpent() internal view returns (uint256) {
        return t.ledger.spent(keccak256(abi.encode(bytes32(0), keccak256("root"))));
    }

    function _wethOf(address who) internal view returns (uint256) {
        return IErc20H(n.weth).balanceOf(who);
    }

    function _has(bytes memory data, bytes4 sel) internal pure returns (bool) {
        for (uint256 i = 0; i + 4 <= data.length; i++) {
            if (data[i] == sel[0] && data[i + 1] == sel[1] && data[i + 2] == sel[2] && data[i + 3] == sel[3]) return true;
        }
        return false;
    }

    function _hasBytes(bytes memory data, bytes memory needle) internal pure returns (bool) {
        if (needle.length == 0 || needle.length > data.length) return needle.length == 0;
        for (uint256 i = 0; i + needle.length <= data.length; i++) {
            uint256 j = 0;
            while (j < needle.length && data[i + j] == needle[j]) j++;
            if (j == needle.length) return true;
        }
        return false;
    }

    function _mandateHeld(HookForkVm.Log[] memory logs, PoolKey memory key)
        internal
        view
        returns (uint256 count, uint256 value)
    {
        bytes32 topic = keccak256("MandateHeld(bytes32,address,uint256)");
        for (uint256 i = 0; i < logs.length; i++) {
            if (logs[i].emitter != address(hook) || logs[i].topics.length != 3 || logs[i].topics[0] != topic) continue;
            require(logs[i].topics[1] == V4Hooks.poolId(key), "MandateHeld pool id");
            require(logs[i].topics[2] == bytes32(uint256(uint160(address(t.traderAccount)))), "MandateHeld account");
            count++;
            value = abi.decode(logs[i].data, (uint256));
        }
    }

    function _bubble(bool ok, bytes memory ret) internal pure {
        if (ok) return;
        assembly ("memory-safe") {
            revert(add(ret, 0x20), mload(ret))
        }
    }

    function _log(string memory what, uint256 v) internal view {
        (bool shown,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,uint256)", what, v));
        shown;
    }

    function _quarantine() internal {
        vm.prank(WATCHER);
        t.rSub.setText(EnsText.encode("sub.agent.root"), "quarantined", "news:pump");
    }

    function testHookSitsOnTheRealPoolManager() public {
        vm.skip(!live);
        require(uint160(address(hook)) & V4Hooks.ALL_HOOK_MASK == hook.FLAGS(), "flagged address");
        require(hook.POOL_MANAGER() == V4Hooks.MAINNET_POOL_MANAGER, "pool manager");
        require(hook.trustedRouter(n.router), "router trusted");
        require(hook.swapperOf(n.router) == address(0), "no locker outside execute");
        PoolKey memory stray = PoolKey(n.usdc, n.weth, 700, 14, address(hook));
        (bool ok, bytes memory ret) = address(pm).call(abi.encodeCall(IV4PoolManager.initialize, (stray, sqrtPrice)));
        require(!ok && _has(ret, ParoleHook.PoolNotRegistered.selector), "unregistered pool opened");
    }

    function testStrangerCannotOpenARegisteredPool() public {
        vm.skip(!live);
        PoolKey memory key = PoolKey(n.usdc, n.weth, 900, 18, address(hook));
        hook.setPolicy(key, ParoleHook.Policy.AgentsOnly);
        vm.prank(STRANGER);
        (bool ok, bytes memory ret) = address(pm).call(abi.encodeCall(IV4PoolManager.initialize, (key, sqrtPrice / 2)));
        require(!ok && _has(ret, ParoleHook.NotOwner.selector), "stranger front-ran the pool at its own price");
        pm.initialize(key, sqrtPrice);
    }

    function testHealthyAgentSwapsThroughTheRealUniversalRouter() public {
        vm.skip(!live);
        uint256 before = _wethOf(address(t.traderAccount));
        vm.recordLogs();
        (bool ok, bytes memory ret, uint256 used) = _agentSwap(openKey, 1_000_000);
        _bubble(ok, ret);
        (uint256 held, uint256 value) = _mandateHeld(vm.getRecordedLogs(), openKey);
        require(held == 1 && value == 1_000_000, "MandateHeld from the hook for this account and value");
        require(_wethOf(address(t.traderAccount)) > before, "no WETH");
        require(_rootSpent() == 1_000_000, "charged once by the account");
        _log("agent swap through UR V4_SWAP, hooked open pool, gas", used);
    }

    function testHealthyAgentSwapsInTheAgentsOnlyPool() public {
        vm.skip(!live);
        uint256 before = _wethOf(address(t.traderAccount));
        vm.recordLogs();
        (bool ok, bytes memory ret,) = _agentSwap(agentsKey, 1_000_000);
        _bubble(ok, ret);
        (uint256 held, uint256 value) = _mandateHeld(vm.getRecordedLogs(), agentsKey);
        require(held == 1 && value == 1_000_000, "MandateHeld from the hook for this account and value");
        require(_wethOf(address(t.traderAccount)) > before, "no WETH");
        require(_rootSpent() == 1_000_000, "charged");
    }

    function testHealthyAgentSellsWethThroughTheHook() public {
        vm.skip(!live);
        (bool ok, bytes memory ret,) = _agentSwap(openKey, 1_000_000);
        _bubble(ok, ret);
        uint256 amountIn = _wethOf(address(t.traderAccount)) / 2;
        (bool known, uint256 expected) = t.traderAccount.valueOf(n.weth, amountIn);
        require(known && expected > 0 && expected <= 1_000_000, "WETH priced by the account's Chainlink feed");

        uint256 usdcBefore = IErc20H(n.usdc).balanceOf(address(t.traderAccount));
        uint256 spentBefore = _rootSpent();
        vm.recordLogs();
        (ok, ret,) = _agentSell(openKey, amountIn);
        _bubble(ok, ret);
        (uint256 held, uint256 value) = _mandateHeld(vm.getRecordedLogs(), openKey);
        require(held == 1 && value == expected, "MandateHeld valued on the WETH input side");
        require(IErc20H(n.usdc).balanceOf(address(t.traderAccount)) > usdcBefore, "no USDC");
        require(_rootSpent() - spentBefore == expected, "charge matches the hook's valuation");
    }

    function testDeployScriptLiquidityStepSeedsATradablePool() public {
        vm.skip(!live);
        PoolKey memory key = PoolKey(n.usdc, n.weth, 2500, 50, address(hook));
        hook.setPolicy(key, ParoleHook.Policy.AgentsOnly);
        pm.initialize(key, sqrtPrice);
        (uint256 liquidity, uint128 max0, uint128 max1) = HookLiquidity.sizeFromToken0(1_000e6, sqrtPrice);
        uint256 usdcBefore = IErc20H(n.usdc).balanceOf(address(this));
        uint256 tokenId = HookLiquidity.mintFullRange(
            HookLiquidity.MAINNET_POSITION_MANAGER, n.permit2, address(pm), key, liquidity, max0, max1, address(this)
        );
        require(IErc721H(HookLiquidity.MAINNET_POSITION_MANAGER).ownerOf(tokenId) == address(this), "position NFT");
        uint256 paid = usdcBefore - IErc20H(n.usdc).balanceOf(address(this));
        require(paid > 990e6 && paid <= max0, "about 1,000 USDC seeded");

        uint256 before = _wethOf(address(t.traderAccount));
        vm.recordLogs();
        (bool ok, bytes memory ret,) = _agentSwap(key, 1_000_000);
        _bubble(ok, ret);
        (uint256 held,) = _mandateHeld(vm.getRecordedLogs(), key);
        require(held == 1, "MandateHeld");
        require(_wethOf(address(t.traderAccount)) > before, "no WETH from the seeded pool");
    }

    function testQuarantinedAgentIsStoppedInsideTheHook() public {
        vm.skip(!live);
        _quarantine();
        (bool ok, bytes memory ret,) = _agentSwap(openKey, 1_000_000);
        require(!ok, "quarantined agent traded");
        require(bytes4(ret) == ParoleAccount.RouterFailed.selector, "stopped in the router call, before the charge");
        require(_has(ret, ParoleHook.AgentQuarantined.selector), "AgentQuarantined from the hook");
        require(_has(ret, IV4Hooks.beforeSwap.selector), "wrapped by the pool manager's beforeSwap call");
        require(_hasBytes(ret, bytes("sub.agent.root")), "names the quarantined node");
        require(_hasBytes(ret, bytes("news:pump")), "gives the quarantine reason");
        require(_rootSpent() == 0, "nothing charged");

        (ok, ret,) = _agentSwap(openKey, _parse(p.quarantineSwapMax));
        _bubble(ok, ret);
        require(_rootSpent() == _parse(p.quarantineSwapMax), "small trade still allowed under quarantine");
    }

    function testOverMandateTradeIsStoppedInsideTheHook() public {
        vm.skip(!live);
        (bool ok, bytes memory ret,) = _agentSwap(openKey, 2_000_000);
        require(!ok, "over-mandate trade went through");
        require(bytes4(ret) == ParoleAccount.RouterFailed.selector, "stopped in the router call");
        require(_has(ret, ParoleHook.OverMandate.selector), "OverMandate from the hook");
        require(_hasBytes(ret, bytes("sub.agent.root")), "names the node whose cap is hit");
        require(_hasBytes(ret, bytes("swapMaxPerCall")), "names the record");
        require(_hasBytes(ret, abi.encode(ParoleLedger.Reason.OverMaxPerCall)), "carries the ledger reason");
        require(_rootSpent() == 0, "nothing charged");
    }

    function testQuarantinedAgentInAPlainPoolIsStoppedByTheChargeAlone() public {
        vm.skip(!live);
        _quarantine();
        (bool ok, bytes memory ret,) = _agentSwap(plainKey, 1_000_000);
        require(!ok, "quarantined agent traded");
        require(bytes4(ret) == ParoleLedger.Refused.selector, "the account's charge refuses without any hook");
        require(_hasBytes(ret, bytes("news:pump")), "same reason");
        require(_rootSpent() == 0, "nothing charged");
    }

    function testApiProxyAgentIsAnUnknownSwapperToTheHook() public {
        vm.skip(!live);
        (bool ok, bytes memory ret,) = _agentCall(n.apiProxy, n.usdc, n.weth, 1_000_000, _proxyCall(agentsKey, 1_000_000));
        require(!ok && bytes4(ret) == ParoleAccount.RouterFailed.selector, "proxy trade into an agents-only pool");
        require(_has(ret, ParoleHook.AgentsOnlyPool.selector), "AgentsOnlyPool from the hook");
        require(_hasBytes(ret, abi.encode(n.apiProxy)), "the hook saw the proxy as the swapper");
        require(_rootSpent() == 0, "nothing charged");

        uint256 before = _wethOf(address(t.traderAccount));
        vm.recordLogs();
        (ok, ret,) = _agentCall(n.apiProxy, n.usdc, n.weth, 1_000_000, _proxyCall(openKey, 1_000_000));
        _bubble(ok, ret);
        (uint256 held,) = _mandateHeld(vm.getRecordedLogs(), openKey);
        require(held == 0, "the hook does not check proxy-routed trades");
        require(_wethOf(address(t.traderAccount)) > before, "no WETH");
        require(_rootSpent() == 1_000_000, "the account's charge still applies");
    }

    function testAgentsOnlyPoolRefusesAStrangerEoa() public {
        vm.skip(!live);
        (bool ok, bytes memory ret,) = _strangerSwap(agentsKey, 1_000_000);
        require(!ok, "stranger swapped in an agents-only pool");
        require(_has(ret, ParoleHook.AgentsOnlyPool.selector), "AgentsOnlyPool from the hook");
        require(_wethOf(STRANGER) == 0, "stranger got WETH");
    }

    function testOpenPoolLetsAStrangerEoaSwap() public {
        vm.skip(!live);
        (bool ok, bytes memory ret, uint256 used) = _strangerSwap(openKey, 1_000_000);
        _bubble(ok, ret);
        require(_wethOf(STRANGER) > 0, "no WETH");
        require(_rootSpent() == 0, "stranger touched the ledger");
        _log("stranger swap through UR V4_SWAP, hooked open pool, gas", used);
    }

    function testColdAgentSwapInThePlainPool() public {
        vm.skip(!live);
        (bool ok, bytes memory ret, uint256 used) = _agentSwap(plainKey, 1_000_000);
        _bubble(ok, ret);
        _log("agent swap through UR V4_SWAP, plain pool, gas", used);
    }

    function testColdStrangerSwapInThePlainPool() public {
        vm.skip(!live);
        (bool ok, bytes memory ret, uint256 used) = _strangerSwap(plainKey, 1_000_000);
        _bubble(ok, ret);
        _log("stranger swap through UR V4_SWAP, plain pool, gas", used);
    }

    function testGasHookedVersusPlainPoolWarm() public {
        vm.skip(!live);
        (bool ok, bytes memory ret,) = _agentSwap(plainKey, 1_000_000);
        _bubble(ok, ret);
        (ok, ret,) = _agentSwap(openKey, 1_000_000);
        _bubble(ok, ret);
        uint256 agentPlain;
        (ok, ret, agentPlain) = _agentSwap(plainKey, 1_000_000);
        _bubble(ok, ret);
        uint256 agentHooked;
        (ok, ret, agentHooked) = _agentSwap(openKey, 1_000_000);
        _bubble(ok, ret);

        (ok, ret,) = _strangerSwap(plainKey, 1_000_000);
        _bubble(ok, ret);
        (ok, ret,) = _strangerSwap(openKey, 1_000_000);
        _bubble(ok, ret);
        uint256 strangerPlain;
        (ok, ret, strangerPlain) = _strangerSwap(plainKey, 1_000_000);
        _bubble(ok, ret);
        uint256 strangerHooked;
        (ok, ret, strangerHooked) = _strangerSwap(openKey, 1_000_000);
        _bubble(ok, ret);

        _log("warm agent ParoleAccount.swap, plain v4 pool, gas", agentPlain);
        _log("warm agent ParoleAccount.swap, hooked v4 pool, gas", agentHooked);
        _log("warm stranger UR.execute, plain v4 pool, gas", strangerPlain);
        _log("warm stranger UR.execute, hooked v4 pool, gas", strangerHooked);
        require(agentHooked > agentPlain && strangerHooked > strangerPlain, "hook costs something");
    }
}
