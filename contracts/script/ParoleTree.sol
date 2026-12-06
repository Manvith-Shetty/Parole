pragma solidity ^0.8.20;

import "../src/MandateRegistrar.sol";
import "../src/ParoleLedger.sol";
import "../src/ParoleAccount.sol";
import "../src/EnsText.sol";

struct EnsGrant {
    address account;
    uint256 roleBitmap;
}

interface IEnsFactory {
    function deployProxy(address implementation, uint256 salt, bytes memory data) external returns (address);
}

interface IEnsUserRegistry {
    function initialize(EnsGrant[] calldata grants) external;
    function register(string calldata label, address owner, address registry, address resolver, uint256 roleBitmap, uint64 expiry)
        external
        returns (uint256);
    function grantRootRoles(uint256 roleBitmap, address account) external returns (bool);
    function setSubregistry(uint256 anyId, address subregistry) external;
    function setParent(address parent, string calldata label) external;
    function getSubregistry(string calldata label) external view returns (address);
    function getResolver(string calldata label) external view returns (address);
    function getExpiry(uint256 anyId) external view returns (uint64);
    function unregister(uint256 anyId) external;
}

interface IEnsPermissionedResolver {
    function initialize(EnsGrant[] calldata grants, bytes[] calldata calls) external;
    function setText(bytes calldata name, string calldata key, string calldata value) external;
    function grantSetterRoles(bytes calldata setterCall, address account) external;
}

abstract contract ParoleTree {
    uint256 internal constant ALL_ROLES = 0x1111111111111111111111111111111111111111111111111111111111111111;
    uint256 internal constant ROLE_REGISTRAR = 1 << 0;
    uint256 internal constant ROLE_RENEW = 1 << 16;
    uint256 internal constant NAME_ROLES = (1 << 12) | (1 << 16) | (1 << 20) | (1 << 24);

    struct Net {
        address registryFactory;
        address resolverFactory;
        address registryImpl;
        address resolverImpl;
        address usdc;
        address weth;
        address permit2;
        address router;
        address routerApi;
        address apiProxy;
        address wethFeed;
        bool mainnet;
    }

    struct Policy {
        string paymentBudgetRoot;
        string paymentBudgetAgent;
        string paymentBudgetSub;
        string swapBudgetRoot;
        string swapBudgetAgent;
        string swapBudgetSub;
        string swapMaxRoot;
        string swapMaxAgent;
        string swapMaxSub;
        string quarantineSwapMax;
        uint64 ttlRoot;
        uint64 ttlAgent;
        uint64 ttlSub;
    }

    struct Actors {
        address owner;
        address watcher;
        address trader;
        address fixer;
        address rootSigner;
        address agentSigner;
        address subSigner;
    }

    struct Tree {
        IEnsUserRegistry top;
        IEnsUserRegistry rootReg;
        IEnsUserRegistry agentReg;
        IEnsPermissionedResolver rRoot;
        IEnsPermissionedResolver rAgent;
        IEnsPermissionedResolver rSub;
        MandateRegistrar registrar;
        ParoleLedger ledger;
        ParoleAccount traderAccount;
        ParoleAccount fixAccount;
    }

    function _net() internal view returns (Net memory n) {
        n.permit2 = 0x000000000022D473030F116dDEE9F6B43aC78BA3;
        n.apiProxy = 0x0000000085E102724e78eCd2F45DC9cA239Affad;
        if (block.chainid == 1) {
            n.registryFactory = 0x6B9BCAAd92b05ED24D3e01950048B73E8633053F;
            n.resolverFactory = 0x77510ba162dfeA3d8989E3f0928a691B345730D2;
            n.registryImpl = 0x3269b830b61b3186Dc6d2f57Cab118E2FBC3E2df;
            n.resolverImpl = 0x565b0F456a04Ac9b48758190e90030623Cff57C5;
            n.usdc = 0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48;
            n.weth = 0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2;
            n.router = 0x23617e59A5925b2A4Bf75d73ff6711cD0b29De85;
            n.routerApi = 0x23617e59A5925b2A4Bf75d73ff6711cD0b29De85;
            n.wethFeed = 0x5f4eC3Df9cbd43714FE2740f5E3616155c5b8419;
            n.mainnet = true;
        } else if (block.chainid == 11155111) {
            n.registryFactory = 0xDa70306C98E97eCe36F997a21368e53298572991;
            n.resolverFactory = 0xDa70306C98E97eCe36F997a21368e53298572991;
            n.registryImpl = 0x0822d199699f0a9D378617817a1439663234a126;
            n.resolverImpl = 0x115eb53F0c60696633855F90b138178Fb40b2b2C;
            n.usdc = 0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238;
            n.weth = 0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14;
            n.router = 0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b;
            n.routerApi = 0x7E4f6c5e954Da5c61B3423D81E2277431Ac043f3;
            n.wethFeed = address(0);
        } else {
            revert("ParoleTree: unsupported chain");
        }
    }

    function _policy(bool mainnet) internal pure returns (Policy memory p) {
        if (mainnet) {
            p = Policy("1000000", "500000", "100000", "20000000", "10000000", "5000000", "5000000", "2000000", "1000000", "500000", 365 days, 300 days, 180 days);
        } else {
            p = Policy("100000", "50000", "10000", "500000000", "200000000", "100000000", "100000000", "50000000", "25000000", "5000000", 180 days, 150 days, 120 days);
        }
    }

    function _toHex(address a) internal pure returns (string memory) {
        bytes memory hexChars = "0123456789abcdef";
        bytes memory out = new bytes(42);
        out[0] = "0";
        out[1] = "x";
        uint160 v = uint160(a);
        for (uint256 i = 0; i < 20; i++) {
            uint8 b = uint8(v >> (8 * (19 - i)));
            out[2 + 2 * i] = hexChars[b >> 4];
            out[3 + 2 * i] = hexChars[b & 0x0f];
        }
        return string(out);
    }

    function _records(
        bytes memory dns,
        string memory paymentBudget,
        string memory services,
        string memory swapBudget,
        string memory swapMax,
        string memory quarantineSwapMax,
        address signer,
        string memory context
    ) internal pure returns (bytes[] memory c) {
        c = new bytes[](14);
        c[0] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "budget", paymentBudget));
        c[1] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "maxPerCall", paymentBudget));
        c[2] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "ratePerMinute", paymentBudget));
        c[3] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "allowedServices", services));
        c[4] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "allowedAssets", "USDC,WETH"));
        c[5] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "swapBudget", swapBudget));
        c[6] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "swapMaxPerCall", swapMax));
        c[7] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "quarantined", "0"));
        c[8] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "quarantineAllows", "inference,swap"));
        c[9] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "quarantineMaxPerCall", "5000"));
        c[10] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "quarantineSwapMaxPerCall", quarantineSwapMax));
        c[11] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "signer", signer == address(0) ? "" : _toHex(signer)));
        c[12] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "description", "Parole agent mandate"));
        c[13] = abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "agent-context", context));
    }

    function _agentContext(string memory name, bool mainnet) internal pure returns (string memory) {
        string memory chain = mainnet ? "Ethereum mainnet" : "Sepolia";
        bytes32 h = keccak256(bytes(name));
        if (h == keccak256("root")) {
            return string.concat(
                "Parole mandate root, owned by the operator's wallet. It is the top of the tree: every payment and swap by agent.root and sub.agent.root is also checked against its limits. budget covers x402 payments in USDC on Hedera. swapBudget covers Uniswap trades between USDC and WETH on ",
                chain,
                ". The watcher can set quarantined, which shrinks those limits."
            );
        }
        if (h == keccak256("agent.root")) {
            return string.concat(
                "Parole agent under root, with the fixer ParoleAccount. It may pay for services over x402 in USDC on Hedera and may trade USDC and WETH on ",
                chain,
                " through Uniswap. allowedServices, budget and swapBudget set what it may spend, and every spend is also checked against root. The watcher can set quarantined, which shrinks those limits."
            );
        }
        if (h == keccak256("sub.agent.root")) {
            return string.concat(
                "Parole sub-agent under agent.root, with the trader ParoleAccount. It may pay for services over x402 in USDC on Hedera and may trade USDC and WETH on ",
                chain,
                " through Uniswap. allowedServices, budget and swapBudget set what it may spend, and every spend is also checked against agent.root and root. The watcher can set quarantined, which shrinks those limits."
            );
        }
        revert("ParoleTree: unknown name");
    }

    function _grants(address owner) internal pure returns (EnsGrant[] memory g) {
        g = new EnsGrant[](1);
        g[0] = EnsGrant(owner, ALL_ROLES);
    }

    function _registry(Net memory n, address owner, bytes32 tag) internal returns (IEnsUserRegistry) {
        return IEnsUserRegistry(
            IEnsFactory(n.registryFactory).deployProxy(
                n.registryImpl,
                uint256(keccak256(abi.encode("parole-registry", tag))),
                abi.encodeCall(IEnsUserRegistry.initialize, (_grants(owner)))
            )
        );
    }

    function _resolver(Net memory n, address owner, bytes32 tag, bytes[] memory calls)
        internal
        returns (IEnsPermissionedResolver)
    {
        return IEnsPermissionedResolver(
            IEnsFactory(n.resolverFactory).deployProxy(
                n.resolverImpl,
                uint256(keccak256(abi.encode("parole-resolver", tag))),
                abi.encodeCall(IEnsPermissionedResolver.initialize, (_grants(owner), calls))
            )
        );
    }

    function _build(Net memory n, Policy memory p, Actors memory a, bytes32 version) internal returns (Tree memory t) {
        bytes memory dnsRoot = EnsText.encode("root");
        bytes memory dnsAgent = EnsText.encode("agent.root");
        bytes memory dnsSub = EnsText.encode("sub.agent.root");

        t.top = _registry(n, a.owner, keccak256(abi.encode(version, "top")));
        t.rootReg = _registry(n, a.owner, keccak256(abi.encode(version, "root")));
        t.agentReg = _registry(n, a.owner, keccak256(abi.encode(version, "agent")));

        t.rRoot = _resolver(n, a.owner, keccak256(abi.encode(version, "root")),
            _records(dnsRoot, p.paymentBudgetRoot, "inference,compute,ops,swap", p.swapBudgetRoot, p.swapMaxRoot, p.quarantineSwapMax, a.rootSigner, _agentContext("root", n.mainnet)));
        t.rAgent = _resolver(n, a.owner, keccak256(abi.encode(version, "agent")),
            _records(dnsAgent, p.paymentBudgetAgent, "inference,compute,ops,swap", p.swapBudgetAgent, p.swapMaxAgent, p.quarantineSwapMax, a.agentSigner, _agentContext("agent.root", n.mainnet)));
        t.rSub = _resolver(n, a.owner, keccak256(abi.encode(version, "sub")),
            _records(dnsSub, p.paymentBudgetSub, "inference,swap", p.swapBudgetSub, p.swapMaxSub, p.quarantineSwapMax, a.subSigner, _agentContext("sub.agent.root", n.mainnet)));

        t.registrar = new MandateRegistrar(IENSRegistry(address(t.top)));
        t.rootReg.grantRootRoles(ROLE_REGISTRAR | ROLE_RENEW, address(t.registrar));
        t.agentReg.grantRootRoles(ROLE_REGISTRAR | ROLE_RENEW, address(t.registrar));

        t.top.register("root", a.owner, address(t.rootReg), address(t.rRoot), NAME_ROLES, uint64(block.timestamp) + p.ttlRoot);
        t.registrar.bindParent(address(t.top), "root", dnsRoot);
        t.registrar.registerChild(
            address(t.rootReg), address(t.top), "root", "agent", a.owner, address(t.rAgent),
            _parse(p.paymentBudgetAgent), uint64(block.timestamp) + p.ttlAgent
        );
        t.rootReg.setSubregistry(uint256(keccak256("agent")), address(t.agentReg));
        t.registrar.bindParent(address(t.rootReg), "agent", dnsAgent);
        t.registrar.registerChild(
            address(t.agentReg), address(t.rootReg), "agent", "sub", a.owner, address(t.rSub),
            _parse(p.paymentBudgetSub), uint64(block.timestamp) + p.ttlSub
        );
        t.rootReg.setParent(address(t.top), "root");
        t.agentReg.setParent(address(t.rootReg), "agent");

        bytes memory quarantineSetter = abi.encodeCall(IEnsPermissionedResolver.setText, ("", "quarantined", ""));
        t.rRoot.grantSetterRoles(quarantineSetter, a.watcher);
        t.rAgent.grantSetterRoles(quarantineSetter, a.watcher);
        t.rSub.grantSetterRoles(quarantineSetter, a.watcher);

        t.ledger = new ParoleLedger(IParoleRegistry(address(t.top)), n.usdc);
        t.ledger.setSymbol(n.usdc, "USDC");
        t.ledger.setSymbol(n.weth, "WETH");
        t.traderAccount = _account(n, t.ledger, a.owner, a.trader);
        t.fixAccount = _account(n, t.ledger, a.owner, a.fixer);
        string[] memory sub = new string[](3);
        sub[0] = "root";
        sub[1] = "agent";
        sub[2] = "sub";
        t.ledger.bindAccount(address(t.traderAccount), sub);
        string[] memory agent = new string[](2);
        agent[0] = "root";
        agent[1] = "agent";
        t.ledger.bindAccount(address(t.fixAccount), agent);
    }

    function _account(Net memory n, ParoleLedger ledger, address owner, address agent) internal returns (ParoleAccount acct) {
        acct = new ParoleAccount(owner, agent, ledger, IPermit2Min(n.permit2));
        acct.setTarget(n.router, ParoleAccount.Approval.Permit2);
        acct.setTarget(n.routerApi, ParoleAccount.Approval.Permit2);
        acct.setTarget(n.apiProxy, ParoleAccount.Approval.Direct);
        acct.setAsset(n.weth, true, IPriceFeed(n.wethFeed));
    }

    function _parse(string memory raw) internal pure returns (uint64 out) {
        bytes memory b = bytes(raw);
        for (uint256 i = 0; i < b.length; i++) {
            out = out * 10 + (uint8(b[i]) - 48);
        }
    }
}
