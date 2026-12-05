// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import "../src/MandateRegistrar.sol";
import "../src/LeashLedger.sol";
import "../src/LeashAccount.sol";

/// @notice Runs against real Sepolia contracts: the ENSv2 factory and
/// implementations, Circle's USDC, WETH, Permit2, the Universal Router and the
/// 0.05% USDC/WETH Uniswap v3 pool. Run:
///   forge test --match-contract LeashForkTest --fork-url $SEPOLIA_RPC_URL -vv
/// Without a Sepolia fork every test returns early.
interface ForkVm {
    function warp(uint256) external;
    function prank(address) external;
}

interface IFactoryF {
    function deployProxy(address implementation, uint256 salt, bytes memory data) external returns (address);
}

interface IUserRegistryF {
    function initialize(address rootAccount, uint256 roleBitmap) external;
    function grantRootRoles(uint256 roleBitmap, address account) external returns (bool);
    function setSubregistry(uint256 anyId, address subregistry) external;
    function setParent(address parent, string calldata label) external;
    function register(string calldata, address, address, address, uint256, uint64) external returns (uint256);
    function unregister(uint256 anyId) external;
}

interface IResolverF {
    function initialize(address admin, uint256 roleBitmap, bytes[] calldata setters) external;
    function setText(bytes32 node, string calldata key, string calldata value) external;
    function text(bytes32 node, string calldata key) external view returns (string memory);
    function authorizeTextRoles(bytes calldata toName, string calldata key, address account, bool grant) external;
}

interface IERC20F {
    function balanceOf(address) external view returns (uint256);
    function transfer(address, uint256) external returns (bool);
}

interface IERC20F2 {
    function allowance(address, address) external view returns (uint256);
}

contract LeashForkTest {
    ForkVm internal constant vm = ForkVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    // ENSv2 Sepolia (same constants as script/DeployMandate.s.sol)
    address internal constant FACTORY = 0x10dC6333CDFe1FCEf624c6e0a8221b91804Cd7ef;
    address internal constant USER_REGISTRY_IMPL = 0x624a25d67B59D587752EbEc8DdeD8827dAe52050;
    address internal constant RESOLVER_IMPL = 0x9EAe5C2730a7dD16BDD1DeE6421a1B91e3B0365e;

    // Tokens and Uniswap on Sepolia
    address internal constant USDC = 0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238;
    address internal constant WETH = 0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14;
    address internal constant PERMIT2 = 0x000000000022D473030F116dDEE9F6B43aC78BA3;
    address internal constant UNIVERSAL_ROUTER = 0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b;
    /// Universal Router 2.1.2 and the approval proxy the Uniswap Trading API uses on Sepolia
    /// (developers.uniswap.org: supported chains; no-Permit2 workflow).
    address internal constant UNIVERSAL_ROUTER_API = 0x7E4f6c5e954Da5c61B3423D81E2277431Ac043f3;
    address internal constant API_PROXY = 0x0000000085E102724e78eCd2F45DC9cA239Affad;
    address internal constant POOL_005 = 0x3289680dD4d6C10bb19b899729cda5eEF58AEfF1; // USDC/WETH 0.05%

    uint256 internal constant ALL_ROLES = 0x1111111111111111111111111111111111111111111111111111111111111111;
    uint256 internal constant REGISTRAR_RENEW = (uint256(1) << 0) | (uint256(1) << 16);

    address internal constant AGENT = address(0xA9E47);
    address internal constant WATCHER = address(0x7A1E7);

    IUserRegistryF internal l1;
    IUserRegistryF internal l2;
    IUserRegistryF internal l3;
    IResolverF internal r1;
    IResolverF internal r2;
    IResolverF internal r3;
    LeashLedger internal ledger;
    LeashAccount internal account;

    bytes32 internal rootNode;
    bytes32 internal agentNode;
    bytes32 internal subNode;

    /// ENSv2 names are ERC-1155 tokens; this test contract owns the tree.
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

    function _onSepolia() internal view returns (bool) {
        return block.chainid == 11155111 && FACTORY.code.length > 0;
    }

    function setUp() public {
        if (!_onSepolia()) return;

        rootNode = keccak256(abi.encode(bytes32(0), keccak256("root")));
        agentNode = keccak256(abi.encode(rootNode, keccak256("agent")));
        subNode = keccak256(abi.encode(agentNode, keccak256("sub")));

        l1 = _registry(rootNode);
        l2 = _registry(agentNode);
        l3 = _registry(subNode);
        r1 = _resolver(0);
        r2 = _resolver(1);
        r3 = _resolver(2);

        MandateRegistrar registrar = new MandateRegistrar(IENSRegistry(address(l1)));
        l1.grantRootRoles(REGISTRAR_RENEW, address(registrar));
        l2.grantRootRoles(REGISTRAR_RENEW, address(registrar));
        l3.grantRootRoles(REGISTRAR_RENEW, address(registrar));

        uint256 bitmap = (uint256(1) << 20) | ((uint256(1) << 20) << 128) | (uint256(1) << 24) | ((uint256(1) << 24) << 128);
        l1.register("root", address(this), address(0), address(r1), bitmap, uint64(block.timestamp + 90 days));
        _seed(r1, rootNode, "1000000000", "500000000");

        registrar.bindParent(address(l1), "root", rootNode);
        registrar.registerChild(address(l2), address(l1), "root", "agent", address(this), address(r2), 50_000, uint64(block.timestamp + 60 days));
        _seed(r2, agentNode, "200000000", "100000000");

        registrar.bindParent(address(l2), "agent", agentNode);
        registrar.registerChild(address(l3), address(l2), "agent", "sub", address(this), address(r3), 10_000, uint64(block.timestamp + 30 days));
        _seed(r3, subNode, "100000000", "25000000");

        l1.setSubregistry(uint256(keccak256("root")), address(l2));
        l2.setSubregistry(uint256(keccak256("agent")), address(l3));
        l2.setParent(address(l1), "root");
        l3.setParent(address(l2), "agent");

        // The taint watcher may write only `quarantined` on the leaf.
        r3.authorizeTextRoles(_dns3("sub", "agent", "root"), "quarantined", WATCHER, true);

        ledger = new LeashLedger(ILeashRegistry(address(l1)), USDC);
        ledger.setSymbol(USDC, "USDC");
        ledger.setSymbol(WETH, "WETH");
        account = new LeashAccount(address(this), AGENT, ledger, IPermit2Min(PERMIT2));
        account.setTarget(UNIVERSAL_ROUTER, LeashAccount.Approval.Permit2);
        account.setTarget(API_PROXY, LeashAccount.Approval.Direct);
        string[] memory labels = new string[](3);
        labels[0] = "root";
        labels[1] = "agent";
        labels[2] = "sub";
        ledger.bindAccount(address(account), labels);

        vm.prank(POOL_005);
        IERC20F(USDC).transfer(address(account), 200_000_000); // 200 test USDC
    }

    function testRealSwapThroughUniversalRouter() public {
        if (!_onSepolia()) return;
        uint256 got = _swap(20_000_000, 1);
        require(got > 0, "no WETH received");
        require(IERC20F(WETH).balanceOf(address(account)) == got, "WETH not in account");
        require(IERC20F(USDC).balanceOf(address(account)) == 180_000_000, "USDC spent");
        require(ledger.spent(subNode) == 20_000_000, "sub charged");
        require(ledger.spent(rootNode) == 20_000_000, "root charged");
    }

    /// The route the Uniswap Trading API uses for accounts that can't sign
    /// (x-permit2-disabled): an exact approval to its proxy, which pulls the
    /// tokens and runs Universal Router 2.1.2.
    function testRealSwapThroughTheApiProxy() public {
        if (!_onSepolia()) return;
        uint256 amountIn = 15_000_000;
        bytes memory commands = hex"00"; // V3_SWAP_EXACT_IN, paid from the router's balance
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(address(account), amountIn, uint256(1), abi.encodePacked(USDC, uint24(500), WETH), false, new uint256[](0));
        bytes memory call_ = abi.encodeWithSignature(
            "execute(address,address,uint256,bytes,bytes[],uint256)",
            UNIVERSAL_ROUTER_API, USDC, amountIn, commands, inputs, block.timestamp + 600
        );
        vm.prank(AGENT);
        uint256 got = account.swap(API_PROXY, USDC, WETH, amountIn, 1, call_);
        require(got > 0, "no WETH through the proxy");
        require(ledger.spent(subNode) == amountIn, "proxy trade charged");
        require(IERC20F2(USDC).allowance(address(account), API_PROXY) == 0, "approval left behind");
    }

    function testRealSwapThroughRouter212Directly() public {
        if (!_onSepolia()) return;
        account.setTarget(UNIVERSAL_ROUTER_API, LeashAccount.Approval.Permit2);
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(address(account), uint256(15_000_000), uint256(1), abi.encodePacked(USDC, uint24(500), WETH), true, new uint256[](0));
        bytes memory call_ =
            abi.encodeWithSignature("execute(bytes,bytes[],uint256)", hex"00", inputs, block.timestamp + 600);
        vm.prank(AGENT);
        require(account.swap(UNIVERSAL_ROUTER_API, USDC, WETH, 15_000_000, 1, call_) > 0, "no WETH from 2.1.2");
    }

    function testRealTreeOverMaxPerCallReverts() public {
        if (!_onSepolia()) return;
        _expectRefusal(30_000_000, LeashLedger.Reason.OverMaxPerCall, "sub.agent.root", "swapMaxPerCall");
    }

    function testWatcherQuarantinesLeafAndTradeReverts() public {
        if (!_onSepolia()) return;
        vm.prank(WATCHER);
        r3.setText(subNode, "quarantined", "news:0x5f3e");
        _expectRefusal(10_000_000, LeashLedger.Reason.Quarantined, "sub.agent.root", "news:0x5f3e");

        vm.prank(WATCHER);
        r3.setText(subNode, "quarantined", "0");
        require(_swap(10_000_000, 1) > 0, "cleared agent should trade");
    }

    function testWatcherCannotRaiseBudget() public {
        if (!_onSepolia()) return;
        vm.prank(WATCHER);
        (bool ok,) = address(r3).call(abi.encodeCall(IResolverF.setText, (subNode, "swapBudget", "999999999999")));
        require(!ok, "watcher raised the budget");
        require(keccak256(bytes(r3.text(subNode, "swapBudget"))) == keccak256("100000000"), "budget changed");
    }

    function testRevokingRootStopsTrading() public {
        if (!_onSepolia()) return;
        l1.unregister(uint256(keccak256("root")));
        _expectRefusal(10_000_000, LeashLedger.Reason.Expired, "root", "expired or revoked");
    }

    function testExpiryStopsTrading() public {
        if (!_onSepolia()) return;
        vm.warp(block.timestamp + 31 days);
        _expectRefusal(10_000_000, LeashLedger.Reason.Expired, "sub.agent.root", "expired or revoked");
    }

    // --- helpers ----------------------------------------------------------

    function _swapCall(uint256 amountIn, uint256 minOut) internal view returns (bytes memory) {
        bytes memory commands = hex"00"; // V3_SWAP_EXACT_IN
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(address(account), amountIn, minOut, abi.encodePacked(USDC, uint24(500), WETH), true);
        return abi.encodeWithSignature("execute(bytes,bytes[],uint256)", commands, inputs, block.timestamp + 600);
    }

    function _swap(uint256 amountIn, uint256 minOut) internal returns (uint256) {
        bytes memory call_ = _swapCall(amountIn, minOut);
        vm.prank(AGENT);
        return account.swap(UNIVERSAL_ROUTER, USDC, WETH, amountIn, minOut, call_);
    }

    function _expectRefusal(uint256 amountIn, LeashLedger.Reason reason, string memory blocker, string memory detail)
        internal
    {
        bytes memory call_ = _swapCall(amountIn, 1);
        uint256 before = IERC20F(USDC).balanceOf(address(account));
        vm.prank(AGENT);
        (bool ok, bytes memory ret) = address(account).call(
            abi.encodeWithSelector(LeashAccount.swap.selector, UNIVERSAL_ROUTER, USDC, WETH, amountIn, 1, call_)
        );
        require(!ok, "trade should be refused");
        require(
            keccak256(ret) == keccak256(abi.encodeWithSelector(LeashLedger.Refused.selector, reason, blocker, detail)),
            "wrong refusal"
        );
        require(IERC20F(USDC).balanceOf(address(account)) == before, "funds moved");
    }

    function _registry(bytes32 node) internal returns (IUserRegistryF) {
        return IUserRegistryF(
            IFactoryF(FACTORY).deployProxy(
                USER_REGISTRY_IMPL,
                uint256(keccak256(abi.encode(keccak256("LeashFork"), node))),
                abi.encodeCall(IUserRegistryF.initialize, (address(this), ALL_ROLES))
            )
        );
    }

    function _resolver(uint256 version) internal returns (IResolverF) {
        return IResolverF(
            IFactoryF(FACTORY).deployProxy(
                RESOLVER_IMPL,
                uint256(keccak256(abi.encode(keccak256("LeashForkResolver"), version))),
                abi.encodeCall(IResolverF.initialize, (address(this), ALL_ROLES, new bytes[](0)))
            )
        );
    }

    function _seed(IResolverF r, bytes32 node, string memory budget, string memory maxPerCall) internal {
        r.setText(node, "budget", "100000");
        r.setText(node, "allowedServices", "inference,ops,swap");
        r.setText(node, "allowedAssets", "USDC,WETH");
        r.setText(node, "swapBudget", budget);
        r.setText(node, "swapMaxPerCall", maxPerCall);
    }

    function _dns3(string memory a, string memory b, string memory c) internal pure returns (bytes memory) {
        return abi.encodePacked(
            uint8(bytes(a).length), a, uint8(bytes(b).length), b, uint8(bytes(c).length), c, uint8(0)
        );
    }
}
