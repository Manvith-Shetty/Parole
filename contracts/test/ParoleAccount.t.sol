pragma solidity ^0.8.20;

import "../src/ParoleLedger.sol";
import "../src/ParoleAccount.sol";

interface ParoleVm {
    function warp(uint256) external;
    function prank(address) external;
}

contract TreeRegistry {
    mapping(uint256 => uint64) public expiries;
    mapping(string => address) public resolvers;
    mapping(string => address) public subregistries;

    function setName(string calldata label, uint64 expiry, address resolver, address sub) external {
        expiries[uint256(keccak256(bytes(label)))] = expiry;
        resolvers[label] = resolver;
        subregistries[label] = sub;
    }

    function setExpiry(string calldata label, uint64 expiry) external {
        expiries[uint256(keccak256(bytes(label)))] = expiry;
    }

    function getExpiry(uint256 anyId) external view returns (uint64) {
        return expiries[anyId];
    }

    function getResolver(string calldata label) external view returns (address) {
        return expiries[uint256(keccak256(bytes(label)))] > block.timestamp ? resolvers[label] : address(0);
    }

    function getSubregistry(string calldata label) external view returns (address) {
        return subregistries[label];
    }
}

contract TextResolver {
    mapping(bytes32 => mapping(string => string)) private records;

    function setText(bytes32 node, string calldata key, string calldata value) external {
        records[node][key] = value;
    }

    function resolve(bytes calldata name, bytes calldata data) external view returns (bytes memory) {
        (, string memory key) = abi.decode(data[4:], (bytes32, string));
        return abi.encode(records[_namehash(name, 0)][key]);
    }

    function _namehash(bytes calldata name, uint256 at) internal pure returns (bytes32) {
        uint256 len = uint8(name[at]);
        if (len == 0) return bytes32(0);
        bytes32 parent = _namehash(name, at + 1 + len);
        return keccak256(abi.encode(parent, keccak256(name[at + 1:at + 1 + len])));
    }
}

contract TestToken {
    uint8 public decimals;
    mapping(address => uint256) public balanceOf;

    constructor(uint8 d) {
        decimals = d;
    }

    mapping(address => mapping(address => uint256)) public allowance;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
    }

    function approve(address spender, uint256 amount) external returns (bool) {
        allowance[msg.sender][spender] = amount;
        return true;
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        require(balanceOf[msg.sender] >= amount, "balance");
        balanceOf[msg.sender] -= amount;
        balanceOf[to] += amount;
        return true;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        require(allowance[from][msg.sender] >= amount, "allowance");
        require(balanceOf[from] >= amount, "balance");
        allowance[from][msg.sender] -= amount;
        balanceOf[from] -= amount;
        balanceOf[to] += amount;
        return true;
    }
}

contract TestPermit2 {
    struct Allowance {
        uint160 amount;
        uint48 expiration;
    }

    mapping(address => mapping(address => mapping(address => Allowance))) public allowances;

    function approve(address token, address spender, uint160 amount, uint48 expiration) external {
        allowances[msg.sender][token][spender] = Allowance(amount, expiration);
    }

    function transferFrom(address from, address to, uint160 amount, address token) external {
        Allowance storage a = allowances[from][token][msg.sender];
        require(block.timestamp <= a.expiration, "permit2 expired");
        require(a.amount >= amount, "permit2 allowance");
        a.amount -= amount;
        require(TestToken(token).transferFrom(from, to, amount), "pull failed");
    }
}

contract TestRouter {
    TestPermit2 public immutable permit2;

    constructor(TestPermit2 p) {
        permit2 = p;
    }

    function swap(address tokenIn, address tokenOut, uint160 amountIn, uint256 amountOut, address recipient)
        external
    {
        permit2.transferFrom(msg.sender, address(this), amountIn, tokenIn);
        TestToken(tokenOut).mint(recipient, amountOut);
    }

    function fail() external pure {
        revert("pool says no");
    }
}

contract TestProxy {
    function execute(address token, address tokenOut, uint256 amount, uint256 amountOut, address recipient) external {
        require(TestToken(token).transferFrom(msg.sender, address(this), amount), "pull failed");
        TestToken(tokenOut).mint(recipient, amountOut);
    }
}

contract TestFeed {
    int256 public answer;
    uint256 public updatedAt;

    constructor(int256 a) {
        answer = a;
        updatedAt = block.timestamp;
    }

    function setUpdatedAt(uint256 t) external {
        updatedAt = t;
    }

    function decimals() external pure returns (uint8) {
        return 8;
    }

    function latestRoundData() external view returns (uint80, int256, uint256, uint256, uint80) {
        return (1, answer, updatedAt, updatedAt, 1);
    }
}

contract ParoleAccountTest {
    ParoleVm internal constant vm = ParoleVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    TreeRegistry internal l1;
    TreeRegistry internal l2;
    TreeRegistry internal l3;
    TextResolver internal r1;
    TextResolver internal r2;
    TextResolver internal r3;
    TextResolver internal r4;
    TestToken internal usdc;
    TestToken internal weth;
    TestToken internal junk;
    TestPermit2 internal permit2;
    TestRouter internal router;
    ParoleLedger internal ledger;
    ParoleAccount internal account;
    ParoleAccount internal sibling;

    address internal constant AGENT = address(0xA11CE);
    address internal constant SIB_AGENT = address(0xB0B0);

    bytes32 internal rootNode;
    bytes32 internal agentNode;
    bytes32 internal subNode;
    bytes32 internal sibNode;

    function setUp() public {
        vm.warp(1_800_000_000);
        uint64 later = uint64(block.timestamp + 30 days);

        l1 = new TreeRegistry();
        l2 = new TreeRegistry();
        l3 = new TreeRegistry();
        r1 = new TextResolver();
        r2 = new TextResolver();
        r3 = new TextResolver();
        r4 = new TextResolver();

        l1.setName("root", later, address(r1), address(l2));
        l2.setName("agent", later, address(r2), address(l3));
        l3.setName("sub", later, address(r3), address(0));
        l3.setName("sib", later, address(r4), address(0));

        rootNode = keccak256(abi.encode(bytes32(0), keccak256("root")));
        agentNode = keccak256(abi.encode(rootNode, keccak256("agent")));
        subNode = keccak256(abi.encode(agentNode, keccak256("sub")));
        sibNode = keccak256(abi.encode(agentNode, keccak256("sib")));

        _seed(r1, rootNode, "1000000000", "1000000000");
        _seed(r2, agentNode, "150000000", "100000000");
        _seed(r3, subNode, "120000000", "50000000");
        _seed(r4, sibNode, "120000000", "50000000");

        usdc = new TestToken(6);
        weth = new TestToken(18);
        junk = new TestToken(18);
        permit2 = new TestPermit2();
        router = new TestRouter(permit2);

        ledger = new ParoleLedger(IParoleRegistry(address(l1)), address(usdc));
        ledger.setSymbol(address(usdc), "USDC");
        ledger.setSymbol(address(weth), "WETH");
        ledger.setSymbol(address(junk), "JUNK");

        account = new ParoleAccount(address(this), AGENT, ledger, IPermit2Min(address(permit2)));
        sibling = new ParoleAccount(address(this), SIB_AGENT, ledger, IPermit2Min(address(permit2)));
        account.setTarget(address(router), ParoleAccount.Approval.Permit2);
        sibling.setTarget(address(router), ParoleAccount.Approval.Permit2);
        account.setAsset(address(weth), true, IPriceFeed(address(0)));
        account.setAsset(address(junk), true, IPriceFeed(address(0)));
        sibling.setAsset(address(weth), true, IPriceFeed(address(0)));
        ledger.bindAccount(address(account), _labels("sub"));
        ledger.bindAccount(address(sibling), _labels("sib"));

        usdc.mint(address(account), 1_000_000_000);
        usdc.mint(address(sibling), 1_000_000_000);
        weth.mint(address(account), 5 ether);
    }

    function testAllowedSwapChargesEveryAncestor() public {
        uint256 out = _buyWeth(account, AGENT, 40_000_000);
        require(out == 0.01 ether, "received");
        require(ledger.spent(subNode) == 40_000_000, "sub spent");
        require(ledger.spent(agentNode) == 40_000_000, "agent spent");
        require(ledger.spent(rootNode) == 40_000_000, "root spent");
        require(usdc.balanceOf(address(account)) == 960_000_000, "usdc left");
        require(_eq(ledger.nameOf(address(account)), "sub.agent.root"), "name");
    }

    function testSellingWithoutAPriceFeedIsRefused() public {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(weth), address(usdc), 1 ether, 3_000_000_000, address(account)));
        _expectRevertData(
            account,
            AGENT,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(weth), address(usdc), 1 ether, 1, call_),
            abi.encodeWithSelector(ParoleAccount.NoPriceFeed.selector, address(weth))
        );
    }

    function testSellingWithAPriceFeedChargesItsValue() public {
        account.setAsset(address(weth), true, IPriceFeed(address(new TestFeed(3000e8))));
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(weth), address(usdc), 0.01 ether, 30_000_000, address(account)));
        vm.prank(AGENT);
        account.swap(address(router), address(weth), address(usdc), 0.01 ether, 29_000_000, call_);
        require(ledger.spent(subNode) == 30_000_000, "sell charged at oracle value");
    }

    function testALossBeyondTheLimitIsRefused() public {
        account.setAsset(address(weth), true, IPriceFeed(address(new TestFeed(3000e8))));
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(weth), address(usdc), 0.01 ether, 20_000_000, address(account)));
        _expectRevertData(
            account,
            AGENT,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(weth), address(usdc), 0.01 ether, 1, call_),
            abi.encodeWithSelector(ParoleAccount.LossTooHigh.selector, 30_000_000, 20_000_000)
        );
    }

    function testAStalePriceIsRefused() public {
        TestFeed feed = new TestFeed(3000e8);
        feed.setUpdatedAt(block.timestamp - 2 days);
        account.setAsset(address(weth), true, IPriceFeed(address(feed)));
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(weth), address(usdc), 0.01 ether, 30_000_000, address(account)));
        _expectRevertData(
            account,
            AGENT,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(weth), address(usdc), 0.01 ether, 1, call_),
            abi.encodeWithSelector(ParoleAccount.StalePrice.selector, address(weth))
        );
    }

    function testZeroMinOutIsRefused() public {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(weth), 10_000_000, 0.01 ether, address(0xDEAD)));
        _expectRevertData(
            account,
            AGENT,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(usdc), address(weth), 10_000_000, 0, call_),
            abi.encodeWithSelector(ParoleAccount.MinOutRequired.selector)
        );
    }

    function testAnAssetTheAccountDoesNotHoldIsRefused() public {
        TestToken other = new TestToken(18);
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(other), 10_000_000, 1 ether, address(account)));
        _expectRevertData(
            account,
            AGENT,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(usdc), address(other), 10_000_000, 1, call_),
            abi.encodeWithSelector(ParoleAccount.AssetNotHeld.selector, address(other))
        );
    }

    function testOnlyOwnerSetsAssetsAndRisk() public {
        vm.prank(AGENT);
        (bool ok,) = address(account).call(abi.encodeCall(ParoleAccount.setAsset, (address(junk), true, IPriceFeed(address(0)))));
        require(!ok, "agent set an asset");
        vm.prank(AGENT);
        (ok,) = address(account).call(abi.encodeCall(ParoleAccount.setRisk, (10_000, 1)));
        require(!ok, "agent set risk");
    }

    function testDryRunMatchesCharge() public view {
        (ParoleLedger.Reason reason,,) = ledger.check(address(account), 40_000_000, address(usdc), address(weth));
        require(reason == ParoleLedger.Reason.Ok, "dry run ok");
        (reason,,) = ledger.check(address(account), 60_000_000, address(usdc), address(weth));
        require(reason == ParoleLedger.Reason.OverMaxPerCall, "dry run over max");
    }

    function testQuarantinedLeafCannotTrade() public {
        r3.setText(subNode, "quarantined", "read untrusted post 0xabc");
        _expectRefused(account, AGENT, 10_000_000, ParoleLedger.Reason.Quarantined, "sub.agent.root", "read untrusted post 0xabc");
    }

    function testQuarantineShrinksInsteadOfFreezing() public {
        r3.setText(subNode, "quarantined", "news:0x5f3e");
        r3.setText(subNode, "quarantineAllows", "swap");
        r3.setText(subNode, "quarantineSwapMaxPerCall", "5000000");
        _buyWeth(account, AGENT, 5_000_000);
        _expectRefused(account, AGENT, 25_000_000, ParoleLedger.Reason.Quarantined, "sub.agent.root", "news:0x5f3e");
    }

    function testQuarantineWithoutSwapAllowedFreezes() public {
        r3.setText(subNode, "quarantined", "logs:api");
        r3.setText(subNode, "quarantineAllows", "inference");
        r3.setText(subNode, "quarantineSwapMaxPerCall", "5000000");
        _expectRefused(account, AGENT, 1_000_000, ParoleLedger.Reason.Quarantined, "sub.agent.root", "logs:api");
    }

    function testQuarantineWithSpacesAroundZeroIsClear() public {
        r3.setText(subNode, "quarantined", " 0 ");
        _buyWeth(account, AGENT, 10_000_000);
    }

    function testQuarantineClearedWithZero() public {
        r3.setText(subNode, "quarantined", "0");
        _buyWeth(account, AGENT, 10_000_000);
    }

    function testQuarantinedRootFreezesWholeTree() public {
        r1.setText(rootNode, "quarantined", "owner freeze");
        _expectRefused(account, AGENT, 10_000_000, ParoleLedger.Reason.Quarantined, "root", "owner freeze");
        _expectRefused(sibling, SIB_AGENT, 10_000_000, ParoleLedger.Reason.Quarantined, "root", "owner freeze");
    }

    function testExpiredParentBlocksChild() public {
        l2.setExpiry("agent", uint64(block.timestamp));
        _expectRefused(account, AGENT, 10_000_000, ParoleLedger.Reason.Expired, "agent.root", "expired or revoked");
    }

    function testOverMaxPerCall() public {
        _expectRefused(account, AGENT, 60_000_000, ParoleLedger.Reason.OverMaxPerCall, "sub.agent.root", "swapMaxPerCall");
    }

    function testSiblingsShareParentBudget() public {
        _buyWeth(account, AGENT, 50_000_000);
        _buyWeth(account, AGENT, 50_000_000);
        _buyWeth(sibling, SIB_AGENT, 50_000_000);
        _expectRefused(sibling, SIB_AGENT, 10_000_000, ParoleLedger.Reason.OverBudget, "agent.root", "swapBudget");
        require(ledger.spent(agentNode) == 150_000_000, "agent total");
    }

    function testLeafBudgetRunsOut() public {
        _buyWeth(account, AGENT, 50_000_000);
        _buyWeth(account, AGENT, 50_000_000);
        _expectRefused(account, AGENT, 30_000_000, ParoleLedger.Reason.OverBudget, "sub.agent.root", "swapBudget");
    }

    function testAssetNotOnAllowList() public {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(junk), 1_000_000, 1, address(account)));
        _expectRevertData(
            account,
            AGENT,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(usdc), address(junk), 1_000_000, 1, call_),
            abi.encodeWithSelector(ParoleLedger.Refused.selector, ParoleLedger.Reason.AssetNotAllowed, "root", "JUNK")
        );
    }

    function testServiceNotAllowed() public {
        r2.setText(agentNode, "allowedServices", "inference,ops");
        _expectRefused(account, AGENT, 10_000_000, ParoleLedger.Reason.ServiceNotAllowed, "agent.root", "swap not in allowedServices");
    }

    function testMissingBudgetRecordFailsClosed() public {
        r3.setText(subNode, "swapBudget", "");
        _expectRefused(account, AGENT, 10_000_000, ParoleLedger.Reason.BadRecord, "sub.agent.root", "swapBudget");
    }

    function testOnlyAgentCanTrade() public {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(weth), 1_000_000, 1, address(account)));
        (bool ok, bytes memory ret) = address(account).call(
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(usdc), address(weth), 1_000_000, 1, call_)
        );
        require(!ok, "stranger traded");
        require(keccak256(ret) == keccak256(abi.encodeWithSelector(ParoleAccount.NotAgent.selector)), "wrong error");
    }

    function testOutputSentElsewhereReverts() public {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(weth), 10_000_000, 0.01 ether, address(0xDEAD)));
        _expectRevertData(
            account,
            AGENT,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(usdc), address(weth), 10_000_000, 1, call_),
            abi.encodeWithSelector(ParoleAccount.ReceivedTooLittle.selector, 0, 1)
        );
    }

    function testRouterCannotPullMoreThanAmountIn() public {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(weth), 20_000_000, 0.01 ether, address(account)));
        vm.prank(AGENT);
        (bool ok,) = address(account).call(
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(usdc), address(weth), 10_000_000, 1, call_)
        );
        require(!ok, "over-pull went through");
        require(usdc.balanceOf(address(account)) == 1_000_000_000, "funds moved");
    }

    function testRouterFailureReverts() public {
        vm.prank(AGENT);
        (bool ok,) = address(account).call(
            abi.encodeWithSelector(
                ParoleAccount.swap.selector, address(router), address(usdc), address(weth), 1_000_000, 1, abi.encodeCall(TestRouter.fail, ())
            )
        );
        require(!ok, "should fail");
    }

    function testProxyTargetGetsAnExactApprovalResetAfter() public {
        TestProxy proxy = new TestProxy();
        account.setTarget(address(proxy), ParoleAccount.Approval.Direct);
        bytes memory call_ = abi.encodeCall(TestProxy.execute, (address(usdc), address(weth), 10_000_000, 0.01 ether, address(account)));
        vm.prank(AGENT);
        account.swap(address(proxy), address(usdc), address(weth), 10_000_000, 0.01 ether, call_);
        require(usdc.allowance(address(account), address(proxy)) == 0, "approval left behind");
        require(ledger.spent(subNode) == 10_000_000, "charged");
    }

    function testProxyCannotTakeMoreThanDeclared() public {
        TestProxy proxy = new TestProxy();
        account.setTarget(address(proxy), ParoleAccount.Approval.Direct);
        bytes memory call_ = abi.encodeCall(TestProxy.execute, (address(usdc), address(weth), 20_000_000, 0.01 ether, address(account)));
        vm.prank(AGENT);
        (bool ok,) = address(account).call(
            abi.encodeCall(ParoleAccount.swap, (address(proxy), address(usdc), address(weth), 10_000_000, 1, call_))
        );
        require(!ok, "proxy took more than declared");
        require(usdc.balanceOf(address(account)) == 1_000_000_000, "funds moved");
    }

    function testUnknownTargetIsRefused() public {
        TestProxy stranger = new TestProxy();
        bytes memory call_ = abi.encodeCall(TestProxy.execute, (address(usdc), address(weth), 1_000_000, 1, address(account)));
        vm.prank(AGENT);
        (bool ok, bytes memory ret) = address(account).call(
            abi.encodeCall(ParoleAccount.swap, (address(stranger), address(usdc), address(weth), 1_000_000, 1, call_))
        );
        require(!ok, "unknown target allowed");
        require(
            keccak256(ret) == keccak256(abi.encodeWithSelector(ParoleAccount.TargetNotAllowed.selector, address(stranger))),
            "wrong error"
        );
    }

    function testOnlyOwnerSetsTargets() public {
        vm.prank(AGENT);
        (bool ok,) = address(account).call(
            abi.encodeCall(ParoleAccount.setTarget, (address(0xBAD), ParoleAccount.Approval.Direct))
        );
        require(!ok, "agent added a target");
    }

    function testOwnerCanWithdrawAgentCannot() public {
        account.withdraw(address(usdc), address(this), 1_000_000);
        require(usdc.balanceOf(address(this)) == 1_000_000, "withdraw");
        vm.prank(AGENT);
        (bool ok,) = address(account).call(abi.encodeCall(ParoleAccount.withdraw, (address(usdc), AGENT, 1)));
        require(!ok, "agent withdrew");
    }

    function _seed(TextResolver r, bytes32 node, string memory budget, string memory maxPerCall) internal {
        r.setText(node, "allowedServices", "inference,ops,swap");
        r.setText(node, "allowedAssets", "USDC,WETH");
        r.setText(node, "swapBudget", budget);
        r.setText(node, "swapMaxPerCall", maxPerCall);
    }

    function _labels(string memory leaf) internal pure returns (string[] memory l) {
        l = new string[](3);
        l[0] = "root";
        l[1] = "agent";
        l[2] = leaf;
    }

    function _buyWeth(ParoleAccount acct, address agent, uint256 usdcIn) internal returns (uint256 out) {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(weth), uint160(usdcIn), 0.01 ether, address(acct)));
        vm.prank(agent);
        out = acct.swap(address(router), address(usdc), address(weth), usdcIn, 0.01 ether, call_);
    }

    function _expectRefused(
        ParoleAccount acct,
        address agent,
        uint256 usdcIn,
        ParoleLedger.Reason reason,
        string memory blocker,
        string memory detail
    ) internal {
        bytes memory call_ = abi.encodeCall(TestRouter.swap, (address(usdc), address(weth), uint160(usdcIn), 0.01 ether, address(acct)));
        _expectRevertData(
            acct,
            agent,
            abi.encodeWithSelector(ParoleAccount.swap.selector, address(router), address(usdc), address(weth), usdcIn, 1, call_),
            abi.encodeWithSelector(ParoleLedger.Refused.selector, reason, blocker, detail)
        );
    }

    function _expectRevertData(ParoleAccount acct, address agent, bytes memory data, bytes memory expected) internal {
        uint256 before = usdc.balanceOf(address(acct));
        vm.prank(agent);
        (bool ok, bytes memory ret) = address(acct).call(data);
        require(!ok, "expected revert");
        require(keccak256(ret) == keccak256(expected), string(abi.encodePacked("wrong revert: ", ret)));
        require(usdc.balanceOf(address(acct)) == before, "funds moved on refusal");
    }

    function _eq(string memory a, string memory b) internal pure returns (bool) {
        return keccak256(bytes(a)) == keccak256(bytes(b));
    }
}
