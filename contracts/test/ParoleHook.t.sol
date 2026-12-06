pragma solidity ^0.8.20;

import "../src/ParoleHook.sol";
import "../script/HookMiner.sol";

interface HookUnitVm {
    function prank(address) external;
}

contract MockLedgerH {
    mapping(address => string) internal names;
    mapping(address => ParoleLedger.Reason) internal verdict;
    uint256 public maxAmount = type(uint256).max;
    address public allowedIn;
    address public allowedOut;

    function bind(address account, string calldata name) external {
        names[account] = name;
    }

    function setVerdict(address account, ParoleLedger.Reason reason) external {
        verdict[account] = reason;
    }

    function setMax(uint256 max) external {
        maxAmount = max;
    }

    function setPair(address tokenIn, address tokenOut) external {
        allowedIn = tokenIn;
        allowedOut = tokenOut;
    }

    function nameOf(address account) external view returns (string memory) {
        return names[account];
    }

    function check(address account, uint256 amount, address tokenIn, address tokenOut)
        external
        view
        returns (ParoleLedger.Reason, string memory, string memory)
    {
        ParoleLedger.Reason r = verdict[account];
        if (r == ParoleLedger.Reason.Quarantined) return (r, "sub.agent.root", "news:pump");
        if (r != ParoleLedger.Reason.Ok) return (r, "agent.root", "refused");
        if (tokenIn != allowedIn || tokenOut != allowedOut) return (ParoleLedger.Reason.AssetNotAllowed, "sub.agent.root", "pair");
        if (amount > maxAmount) return (ParoleLedger.Reason.OverMaxPerCall, "sub.agent.root", "swapMaxPerCall");
        return (ParoleLedger.Reason.Ok, "", "");
    }
}

contract WritingLedgerH {
    uint256 public writes;

    function nameOf(address) external pure returns (string memory) {
        return "sub.agent.root";
    }

    function check(address, uint256, address, address) external returns (ParoleLedger.Reason, string memory, string memory) {
        writes++;
        return (ParoleLedger.Reason.Ok, "", "");
    }
}

contract MockAccountH {
    bool public known = true;
    uint256 public mul = 1;
    uint256 public div = 1;

    function setPrice(bool known_, uint256 mul_, uint256 div_) external {
        known = known_;
        mul = mul_;
        div = div_;
    }

    function valueOf(address, uint256 amount) external view returns (bool, uint256) {
        if (!known) return (false, 0);
        return (true, amount * mul / div);
    }
}

contract MockRouterH {
    address public who;

    function set(address next) external {
        who = next;
    }

    function msgSender() external view returns (address) {
        return who;
    }
}

contract SilentRouterH {}

contract ParoleHookTest {
    HookUnitVm internal constant vm = HookUnitVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    address internal constant PM = address(0x4444);
    address internal constant USDC = address(0x1000);
    address internal constant WETH = address(0x2000);
    address internal constant STRANGER = address(0xBAD);

    MockLedgerH internal ledger;
    MockAccountH internal agent;
    MockRouterH internal router;
    MockRouterH internal spoofer;
    SilentRouterH internal silent;
    ParoleHook internal hook;
    PoolKey internal openKey;
    PoolKey internal agentsKey;

    function setUp() public {
        ledger = new MockLedgerH();
        agent = new MockAccountH();
        router = new MockRouterH();
        spoofer = new MockRouterH();
        silent = new SilentRouterH();
        ledger.bind(address(agent), "sub.agent.root");
        ledger.setPair(USDC, WETH);
        address[] memory routers = new address[](2);
        routers[0] = address(router);
        routers[1] = address(silent);
        hook = _deploy(ParoleLedger(address(ledger)), routers);
        openKey = PoolKey(USDC, WETH, 500, 10, address(hook));
        agentsKey = PoolKey(USDC, WETH, 3000, 60, address(hook));
        hook.setPolicy(openKey, ParoleHook.Policy.Open);
        hook.setPolicy(agentsKey, ParoleHook.Policy.AgentsOnly);
    }

    function _deploy(ParoleLedger l, address[] memory routers) internal returns (ParoleHook h) {
        bytes memory args = abi.encode(PM, l, address(this), routers);
        bytes memory initCode = abi.encodePacked(type(ParoleHook).creationCode, args);
        (bytes32 salt, address at) = HookMiner.find(address(this), _flags(), keccak256(initCode), 0, 1_000_000);
        h = new ParoleHook{salt: salt}(PM, l, address(this), routers);
        require(address(h) == at, "mined address");
    }

    function _flags() internal pure returns (uint160) {
        return V4Hooks.BEFORE_INITIALIZE_FLAG | V4Hooks.BEFORE_SWAP_FLAG;
    }

    function _exactIn(bool zeroForOne, uint256 amount) internal pure returns (SwapParams memory) {
        return SwapParams(zeroForOne, -int256(amount), 0);
    }

    function _swap(address sender, PoolKey memory key, SwapParams memory params) internal returns (bool, bytes memory) {
        vm.prank(PM);
        return address(hook).call(abi.encodeCall(IV4Hooks.beforeSwap, (sender, key, params, "")));
    }

    function _passes(address sender, PoolKey memory key, SwapParams memory params) internal {
        (bool ok, bytes memory ret) = _swap(sender, key, params);
        require(ok, "swap refused");
        require(ret.length == 96, "beforeSwap must return 96 bytes");
        (bytes4 sel, int256 delta, uint24 fee) = abi.decode(ret, (bytes4, int256, uint24));
        require(sel == IV4Hooks.beforeSwap.selector && delta == 0 && fee == 0, "return values");
    }

    function _refused(address sender, PoolKey memory key, SwapParams memory params, bytes4 err) internal {
        (bool ok, bytes memory ret) = _swap(sender, key, params);
        require(!ok, "swap went through");
        require(bytes4(ret) == err, "wrong error");
    }

    function testFlagsMatchTheAddressAndTheCanonicalSelectors() public view {
        require(hook.FLAGS() == 0x2080, "flags");
        require(uint160(address(hook)) & V4Hooks.ALL_HOOK_MASK == 0x2080, "address bits");
        require(
            IV4Hooks.beforeSwap.selector
                == bytes4(keccak256("beforeSwap(address,(address,address,uint24,int24,address),(bool,int256,uint160),bytes)")),
            "beforeSwap selector"
        );
        require(IV4Hooks.beforeSwap.selector == 0x575e24b4, "beforeSwap selector literal");
        require(
            IV4Hooks.beforeInitialize.selector
                == bytes4(keccak256("beforeInitialize(address,(address,address,uint24,int24,address),uint160)")),
            "beforeInitialize selector"
        );
        require(IV4Hooks.beforeInitialize.selector == 0xdc98354e, "beforeInitialize selector literal");
    }

    function testDeployingAtAnUnflaggedAddressFails() public {
        address[] memory routers = new address[](0);
        try new ParoleHook(PM, ParoleLedger(address(ledger)), address(this), routers) returns (ParoleHook) {
            revert("deployed at an unflagged address");
        } catch (bytes memory err) {
            require(bytes4(err) == ParoleHook.HookAddressMismatch.selector, "mismatch error");
        }
    }

    function testOnlyThePoolManagerMayCallTheHooks() public {
        (bool ok, bytes memory ret) =
            address(hook).call(abi.encodeCall(IV4Hooks.beforeSwap, (address(router), openKey, _exactIn(true, 1), "")));
        require(!ok && bytes4(ret) == ParoleHook.NotPoolManager.selector, "beforeSwap open to anyone");
        (ok, ret) = address(hook).call(abi.encodeCall(IV4Hooks.beforeInitialize, (address(this), openKey, uint160(1 << 96))));
        require(!ok && bytes4(ret) == ParoleHook.NotPoolManager.selector, "beforeInitialize open to anyone");
    }

    function testInitializeNeedsARegisteredPool() public {
        vm.prank(PM);
        require(hook.beforeInitialize(address(this), agentsKey, uint160(1 << 96)) == IV4Hooks.beforeInitialize.selector, "registered");
        PoolKey memory stray = PoolKey(USDC, WETH, 100, 1, address(hook));
        vm.prank(PM);
        (bool ok, bytes memory ret) =
            address(hook).call(abi.encodeCall(IV4Hooks.beforeInitialize, (address(this), stray, uint160(1 << 96))));
        require(!ok && bytes4(ret) == ParoleHook.PoolNotRegistered.selector, "stray pool opened");
    }

    function testOnlyTheOwnerMayOpenARegisteredPool() public {
        vm.prank(PM);
        (bool ok, bytes memory ret) =
            address(hook).call(abi.encodeCall(IV4Hooks.beforeInitialize, (STRANGER, agentsKey, uint160(1 << 96))));
        require(!ok && bytes4(ret) == ParoleHook.NotOwner.selector, "stranger opened a registered pool");
        hook.transferOwnership(STRANGER);
        vm.prank(PM);
        require(hook.beforeInitialize(STRANGER, agentsKey, uint160(1 << 96)) == IV4Hooks.beforeInitialize.selector, "new owner");
        vm.prank(PM);
        (ok, ret) = address(hook).call(abi.encodeCall(IV4Hooks.beforeInitialize, (address(this), agentsKey, uint160(1 << 96))));
        require(!ok && bytes4(ret) == ParoleHook.NotOwner.selector, "old owner still opens pools");
    }

    function testOwnershipCannotBeBurned() public {
        (bool ok, bytes memory ret) = address(hook).call(abi.encodeCall(ParoleHook.transferOwnership, (address(0))));
        require(!ok && bytes4(ret) == ParoleHook.ZeroOwner.selector, "owner burned");
        require(hook.owner() == address(this), "owner kept");
    }

    function testEachHopIsCheckedWithItsOwnPair() public {
        router.set(address(agent));
        address dai = address(0x3000);
        PoolKey memory hop = PoolKey(WETH, dai, 500, 10, address(hook));
        hook.setPolicy(hop, ParoleHook.Policy.Open);
        _passes(address(router), openKey, _exactIn(true, 1));
        (bool ok, bytes memory ret) = _swap(address(router), hop, _exactIn(true, 1));
        require(!ok && bytes4(ret) == ParoleHook.OverMandate.selector, "second hop not checked on its own pair");
        (, ParoleLedger.Reason reason,,) = abi.decode(_args(ret), (address, ParoleLedger.Reason, string, string));
        require(reason == ParoleLedger.Reason.AssetNotAllowed, "pair refused");
    }

    function _args(bytes memory ret) internal pure returns (bytes memory out) {
        out = new bytes(ret.length - 4);
        for (uint256 i = 0; i < out.length; i++) {
            out[i] = ret[i + 4];
        }
    }

    function testPolicyIsKeyedByPoolId() public view {
        require(hook.policyOf(keccak256(abi.encode(openKey))) == ParoleHook.Policy.Open, "open");
        require(hook.policyOf(keccak256(abi.encode(agentsKey))) == ParoleHook.Policy.AgentsOnly, "agents");
        require(hook.poolId(openKey) == keccak256(abi.encode(openKey)), "pool id");
    }

    function testAgentsOnlyRefusesUnknownSwappers() public {
        router.set(STRANGER);
        _refused(address(router), agentsKey, _exactIn(true, 1_000_000), ParoleHook.AgentsOnlyPool.selector);
        _refused(STRANGER, agentsKey, _exactIn(true, 1_000_000), ParoleHook.AgentsOnlyPool.selector);
    }

    function testOpenPoolLetsUnknownSwappersThrough() public {
        router.set(STRANGER);
        _passes(address(router), openKey, _exactIn(true, 1_000_000));
        _passes(STRANGER, openKey, SwapParams(false, 5, 0));
    }

    function testHealthyAgentPassesInBothPolicies() public {
        router.set(address(agent));
        ledger.setMax(1_000_000);
        _passes(address(router), openKey, _exactIn(true, 1_000_000));
        _passes(address(router), agentsKey, _exactIn(true, 1_000_000));
    }

    function testQuarantinedAgentIsRefused() public {
        router.set(address(agent));
        ledger.setVerdict(address(agent), ParoleLedger.Reason.Quarantined);
        _refused(address(router), openKey, _exactIn(true, 1), ParoleHook.AgentQuarantined.selector);
        _refused(address(router), agentsKey, _exactIn(true, 1), ParoleHook.AgentQuarantined.selector);
    }

    function testAgentOverItsMandateIsRefused() public {
        router.set(address(agent));
        ledger.setMax(1_000_000);
        _refused(address(router), openKey, _exactIn(true, 1_000_001), ParoleHook.OverMandate.selector);
        ledger.setMax(type(uint256).max);
        ledger.setVerdict(address(agent), ParoleLedger.Reason.Expired);
        _refused(address(router), openKey, _exactIn(true, 1), ParoleHook.OverMandate.selector);
    }

    function testTradeIsValuedInTheBudgetAssetOnTheInputSide() public {
        router.set(address(agent));
        ledger.setMax(1_000_000);
        agent.setPrice(true, 2000, 1e12);
        ledger.setPair(WETH, USDC);
        _passes(address(router), openKey, _exactIn(false, 0.0005 ether));
        _refused(address(router), openKey, _exactIn(false, 0.0006 ether), ParoleHook.OverMandate.selector);
        _refused(address(router), openKey, _exactIn(true, 1), ParoleHook.OverMandate.selector);
    }

    function testUnpricedTradeIsRefused() public {
        router.set(address(agent));
        agent.setPrice(false, 0, 1);
        _refused(address(router), openKey, _exactIn(false, 1), ParoleHook.UnpricedTrade.selector);
    }

    function testExactOutputIsRefusedForAgentsOnly() public {
        router.set(address(agent));
        _refused(address(router), openKey, SwapParams(true, 1_000, 0), ParoleHook.ExactOutputRefused.selector);
        router.set(STRANGER);
        _passes(address(router), openKey, SwapParams(true, 1_000, 0));
    }

    function testUntrustedRouterCannotSpoofItsSender() public {
        spoofer.set(address(agent));
        require(hook.swapperOf(address(spoofer)) == address(0), "spoofer believed");
        _refused(address(spoofer), agentsKey, _exactIn(true, 1), ParoleHook.AgentsOnlyPool.selector);
        ledger.setVerdict(address(agent), ParoleLedger.Reason.Quarantined);
        router.set(address(agent));
        _refused(address(router), openKey, _exactIn(true, 1), ParoleHook.AgentQuarantined.selector);
        _passes(address(spoofer), openKey, _exactIn(true, 1));
    }

    function testTrustedRouterWithoutMsgSenderIsUnknown() public {
        require(hook.swapperOf(address(silent)) == address(0), "silent router");
        _refused(address(silent), agentsKey, _exactIn(true, 1), ParoleHook.AgentsOnlyPool.selector);
        _passes(address(silent), openKey, _exactIn(true, 1));
    }

    function testDistrustingARouterDemotesItsSwappers() public {
        router.set(address(agent));
        _passes(address(router), agentsKey, _exactIn(true, 1));
        hook.setTrustedRouter(address(router), false);
        _refused(address(router), agentsKey, _exactIn(true, 1), ParoleHook.AgentsOnlyPool.selector);
    }

    function testLedgerIsOnlyRead() public {
        WritingLedgerH writer = new WritingLedgerH();
        address[] memory routers = new address[](1);
        routers[0] = address(router);
        ParoleHook h = _deploy(ParoleLedger(address(writer)), routers);
        PoolKey memory key = PoolKey(USDC, WETH, 500, 10, address(h));
        h.setPolicy(key, ParoleHook.Policy.Open);
        router.set(address(agent));
        vm.prank(PM);
        (bool ok,) = address(h).call{gas: 3_000_000}(abi.encodeCall(IV4Hooks.beforeSwap, (address(router), key, _exactIn(true, 1), "")));
        require(!ok, "the hook let the ledger write");
        require(writer.writes() == 0, "ledger state changed");
    }

    function testAdminIsOwnerOnly() public {
        vm.prank(STRANGER);
        (bool ok, bytes memory ret) = address(hook).call(abi.encodeCall(ParoleHook.setPolicy, (openKey, ParoleHook.Policy.AgentsOnly)));
        require(!ok && bytes4(ret) == ParoleHook.NotOwner.selector, "stranger set policy");
        vm.prank(STRANGER);
        (ok, ret) = address(hook).call(abi.encodeCall(ParoleHook.setTrustedRouter, (address(spoofer), true)));
        require(!ok && bytes4(ret) == ParoleHook.NotOwner.selector, "stranger trusted a router");
        vm.prank(STRANGER);
        (ok, ret) = address(hook).call(abi.encodeCall(ParoleHook.transferOwnership, (STRANGER)));
        require(!ok && bytes4(ret) == ParoleHook.NotOwner.selector, "stranger took the hook");

        PoolKey memory other = PoolKey(USDC, WETH, 500, 10, address(0x1234));
        (ok, ret) = address(hook).call(abi.encodeCall(ParoleHook.setPolicy, (other, ParoleHook.Policy.Open)));
        require(!ok && bytes4(ret) == ParoleHook.NotThisHook.selector, "policy for another hook");
        (ok, ret) = address(hook).call(abi.encodeCall(ParoleHook.setPolicy, (openKey, ParoleHook.Policy.Unset)));
        require(!ok && bytes4(ret) == ParoleHook.BadPolicy.selector, "unset policy");

        hook.setPolicy(openKey, ParoleHook.Policy.AgentsOnly);
        router.set(STRANGER);
        _refused(address(router), openKey, _exactIn(true, 1), ParoleHook.AgentsOnlyPool.selector);
        hook.transferOwnership(STRANGER);
        require(hook.owner() == STRANGER, "owner");
        (ok,) = address(hook).call(abi.encodeCall(ParoleHook.setTrustedRouter, (address(spoofer), true)));
        require(!ok, "old owner still admin");
    }
}
