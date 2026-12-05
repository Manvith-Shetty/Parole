// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import "../src/MandateRegistrar.sol";
import "../src/LeashLedger.sol";
import "../src/LeashAccount.sol";

interface QVm {
    function envUint(string calldata) external view returns (uint256);
    function envAddress(string calldata) external view returns (address);
    function addr(uint256) external pure returns (address);
    function startBroadcast(uint256) external;
    function stopBroadcast() external;
    function toString(address) external pure returns (string memory);
}

address constant Q_FACTORY = 0x10dC6333CDFe1FCEf624c6e0a8221b91804Cd7ef;
address constant Q_USER_REGISTRY_IMPL = 0x624a25d67B59D587752EbEc8DdeD8827dAe52050;
address constant Q_RESOLVER_IMPL = 0x9EAe5C2730a7dD16BDD1DeE6421a1B91e3B0365e;

address constant Q_USDC = 0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238;
address constant Q_WETH = 0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14;
address constant Q_PERMIT2 = 0x000000000022D473030F116dDEE9F6B43aC78BA3;
address constant Q_UNIVERSAL_ROUTER = 0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b;
// The approval proxy the Uniswap Trading API targets with x-permit2-disabled,
// and Universal Router 2.1.2, which the API routes through on Sepolia.
address constant Q_API_PROXY = 0x0000000085E102724e78eCd2F45DC9cA239Affad;
address constant Q_UNIVERSAL_ROUTER_API = 0x7E4f6c5e954Da5c61B3423D81E2277431Ac043f3;

interface IQFactory {
    function deployProxy(address implementation, uint256 salt, bytes memory data) external returns (address);
}

interface IQRegistry {
    function initialize(address rootAccount, uint256 roleBitmap) external;
    function grantRootRoles(uint256 roleBitmap, address account) external returns (bool);
    function setSubregistry(uint256 anyId, address subregistry) external;
    function setParent(address parent, string calldata label) external;
}

interface IQResolver {
    function initialize(address admin, uint256 roleBitmap, bytes[] calldata setters) external;
    function setText(bytes32 node, string calldata key, string calldata value) external;
    function authorizeTextRoles(bytes calldata toName, string calldata key, address account, bool grant) external;
}

/// @notice Leash v2 (Agentic Markets): a fresh mandate tree with quarantine
/// and swap limits, plus the LeashLedger and one LeashAccount per agent.
///
///   root -> agent -> sub
///
/// - every name gets `swap` in allowedServices and swapBudget/swapMaxPerCall
/// - while quarantined a name may only buy `quarantineAllows`, up to
///   `quarantineMaxPerCall` (inference and small swaps; no ops or compute)
/// - WATCHER may write only the `quarantined` record, on every name
/// - TRADER_AGENT is the session key of the account bound to `sub.agent.root`
///   (the trading agent); FIX_AGENT the one bound to `agent.root`
///
/// Env: DEPLOYER_KEY, WATCHER, TRADER_AGENT, FIX_AGENT. Run:
///   forge script script/DeployQuarantine.s.sol --rpc-url $SEPOLIA_RPC_URL --broadcast
contract DeployQuarantine {
    QVm internal constant vm = QVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    uint256 internal constant ALL_ROLES = 0x1111111111111111111111111111111111111111111111111111111111111111;
    uint256 internal constant REGISTRAR_RENEW = (uint256(1) << 0) | (uint256(1) << 16);
    /// Version tag in every CREATE2 salt, so this never collides with v1.
    bytes32 internal constant VERSION = keccak256("leash-v2-quarantine");

    struct Tree {
        IQRegistry l1;
        IQRegistry l2;
        IQRegistry l3;
        IQResolver r1;
        IQResolver r2;
        IQResolver r3;
        bytes32 rootNode;
        bytes32 agentNode;
        bytes32 subNode;
    }

    event Deployed(string what, address at);

    function run() external {
        uint256 deployerKey = vm.envUint("DEPLOYER_KEY");
        address watcher = vm.envAddress("WATCHER");
        address trader = vm.envAddress("TRADER_AGENT");
        address fixer = vm.envAddress("FIX_AGENT");
        address deployer = vm.addr(deployerKey);

        vm.startBroadcast(deployerKey);
        Tree memory t = _tree(deployer);
        _records(t);
        _watcher(t, watcher);
        _accounts(t, deployer, trader, fixer);
        vm.stopBroadcast();
    }

    function _tree(address deployer) internal returns (Tree memory t) {
        t.rootNode = keccak256(abi.encode(bytes32(0), keccak256("root")));
        t.agentNode = keccak256(abi.encode(t.rootNode, keccak256("agent")));
        t.subNode = keccak256(abi.encode(t.agentNode, keccak256("sub")));

        t.l1 = _registry(deployer, t.rootNode);
        t.l2 = _registry(deployer, t.agentNode);
        t.l3 = _registry(deployer, t.subNode);
        t.r1 = _resolver(deployer, 0);
        t.r2 = _resolver(deployer, 1);
        t.r3 = _resolver(deployer, 2);
        emit Deployed("L1 registry (root)", address(t.l1));
        emit Deployed("L2 registry (agent)", address(t.l2));
        emit Deployed("L3 registry (sub)", address(t.l3));

        MandateRegistrar registrar = new MandateRegistrar(IENSRegistry(address(t.l1)));
        emit Deployed("MandateRegistrar", address(registrar));
        t.l1.grantRootRoles(REGISTRAR_RENEW, address(registrar));
        t.l2.grantRootRoles(REGISTRAR_RENEW, address(registrar));
        t.l3.grantRootRoles(REGISTRAR_RENEW, address(registrar));

        uint256 bitmap = (uint256(1) << 20) | ((uint256(1) << 20) << 128) | (uint256(1) << 24) | ((uint256(1) << 24) << 128);
        IENSRegistry(address(t.l1)).register("root", deployer, address(0), address(t.r1), bitmap, uint64(block.timestamp + 180 days));
        t.r1.setText(t.rootNode, "budget", "100000");

        registrar.bindParent(address(t.l1), "root", t.rootNode);
        registrar.registerChild(address(t.l2), address(t.l1), "root", "agent", deployer, address(t.r2), 50_000, uint64(block.timestamp + 150 days));
        t.r2.setText(t.agentNode, "budget", "50000");

        registrar.bindParent(address(t.l2), "agent", t.agentNode);
        registrar.registerChild(address(t.l3), address(t.l2), "agent", "sub", deployer, address(t.r3), 10_000, uint64(block.timestamp + 120 days));
        t.r3.setText(t.subNode, "budget", "10000");

        t.l1.setSubregistry(uint256(keccak256("root")), address(t.l2));
        t.l2.setSubregistry(uint256(keccak256("agent")), address(t.l3));
        t.l2.setParent(address(t.l1), "root");
        t.l3.setParent(address(t.l2), "agent");
    }

    /// Payments (Hedera, USDC atomic units) and swaps (Sepolia, USDC atomic units).
    function _records(Tree memory t) internal {
        _policy(t.r1, t.rootNode, "100000", "100000", "inference,compute,ops,swap", "500000000", "100000000");
        _policy(t.r2, t.agentNode, "50000", "50000", "inference,compute,ops,swap", "200000000", "50000000");
        _policy(t.r3, t.subNode, "10000", "5000", "inference,swap", "100000000", "25000000");
        // While quarantined: everyone may still pay to think (inference), the
        // trader may still make small trades, nobody may repair or rent.
        _quarantinePolicy(t.r1, t.rootNode, "inference,swap", "5000000");
        _quarantinePolicy(t.r2, t.agentNode, "inference,swap", "5000000");
        _quarantinePolicy(t.r3, t.subNode, "inference,swap", "5000000");
    }

    function _quarantinePolicy(IQResolver r, bytes32 node, string memory allows, string memory maxPerCall) internal {
        r.setText(node, "quarantineAllows", allows);
        r.setText(node, "quarantineMaxPerCall", maxPerCall);
    }

    function _policy(
        IQResolver r,
        bytes32 node,
        string memory ratePerMinute,
        string memory maxPerCall,
        string memory services,
        string memory swapBudget,
        string memory swapMaxPerCall
    ) internal {
        r.setText(node, "ratePerMinute", ratePerMinute);
        r.setText(node, "maxPerCall", maxPerCall);
        r.setText(node, "allowedServices", services);
        r.setText(node, "allowedAssets", "USDC,WETH");
        r.setText(node, "swapBudget", swapBudget);
        r.setText(node, "swapMaxPerCall", swapMaxPerCall);
        r.setText(node, "quarantined", "0");
    }

    function _watcher(Tree memory t, address watcher) internal {
        t.r1.authorizeTextRoles(_dns1("root"), "quarantined", watcher, true);
        t.r2.authorizeTextRoles(_dns2("agent", "root"), "quarantined", watcher, true);
        t.r3.authorizeTextRoles(_dns3("sub", "agent", "root"), "quarantined", watcher, true);
    }

    function _accounts(Tree memory t, address deployer, address trader, address fixer) internal {
        LeashLedger ledger = new LeashLedger(ILeashRegistry(address(t.l1)), Q_USDC);
        emit Deployed("LeashLedger", address(ledger));
        ledger.setSymbol(Q_USDC, "USDC");
        ledger.setSymbol(Q_WETH, "WETH");

        LeashAccount traderAccount = new LeashAccount(deployer, trader, ledger, IPermit2Min(Q_PERMIT2));
        LeashAccount fixAccount = new LeashAccount(deployer, fixer, ledger, IPermit2Min(Q_PERMIT2));
        _targets(traderAccount);
        _targets(fixAccount);
        emit Deployed("LeashAccount sub.agent.root", address(traderAccount));
        emit Deployed("LeashAccount agent.root", address(fixAccount));

        string[] memory sub = new string[](3);
        sub[0] = "root";
        sub[1] = "agent";
        sub[2] = "sub";
        ledger.bindAccount(address(traderAccount), sub);
        string[] memory agent = new string[](2);
        agent[0] = "root";
        agent[1] = "agent";
        ledger.bindAccount(address(fixAccount), agent);
    }

    /// Where the agents may trade: the Universal Routers through Permit2, and
    /// the Uniswap API's approval proxy through an exact, one-call approval.
    function _targets(LeashAccount account) internal {
        account.setTarget(Q_UNIVERSAL_ROUTER, LeashAccount.Approval.Permit2);
        account.setTarget(Q_UNIVERSAL_ROUTER_API, LeashAccount.Approval.Permit2);
        account.setTarget(Q_API_PROXY, LeashAccount.Approval.Direct);
    }

    function _registry(address deployer, bytes32 node) internal returns (IQRegistry) {
        return IQRegistry(
            IQFactory(Q_FACTORY).deployProxy(
                Q_USER_REGISTRY_IMPL,
                uint256(keccak256(abi.encode(VERSION, keccak256("UserRegistry"), node))),
                abi.encodeCall(IQRegistry.initialize, (deployer, ALL_ROLES))
            )
        );
    }

    function _resolver(address deployer, uint256 version) internal returns (IQResolver) {
        return IQResolver(
            IQFactory(Q_FACTORY).deployProxy(
                Q_RESOLVER_IMPL,
                uint256(keccak256(abi.encode(VERSION, keccak256("OwnedResolver"), deployer, version))),
                abi.encodeCall(IQResolver.initialize, (deployer, ALL_ROLES, new bytes[](0)))
            )
        );
    }

    function _dns1(string memory a) internal pure returns (bytes memory) {
        return abi.encodePacked(uint8(bytes(a).length), a, uint8(0));
    }

    function _dns2(string memory a, string memory b) internal pure returns (bytes memory) {
        return abi.encodePacked(uint8(bytes(a).length), a, uint8(bytes(b).length), b, uint8(0));
    }

    function _dns3(string memory a, string memory b, string memory c) internal pure returns (bytes memory) {
        return abi.encodePacked(uint8(bytes(a).length), a, uint8(bytes(b).length), b, uint8(bytes(c).length), c, uint8(0));
    }
}
