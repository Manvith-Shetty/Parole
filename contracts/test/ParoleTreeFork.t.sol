pragma solidity ^0.8.20;

import "../script/ParoleTree.sol";

interface TreeVm {
    struct Log {
        bytes32[] topics;
        bytes data;
        address emitter;
    }

    function warp(uint256) external;
    function skip(bool) external;
    function prank(address) external;
    function recordLogs() external;
    function getRecordedLogs() external returns (Log[] memory);
}

interface RolesT {
    function revokeRoles(uint256 resource, uint256 roleBitmap, address account) external returns (bool);
}

interface IErc20T {
    function balanceOf(address) external view returns (uint256);
    function transfer(address, uint256) external returns (bool);
    function allowance(address, address) external view returns (uint256);
}

interface IWethT {
    function deposit() external payable;
}

interface ResolveT {
    function resolve(bytes calldata name, bytes calldata data) external view returns (bytes memory);
}

contract ParoleTreeForkTest is ParoleTree {
    TreeVm internal constant vm = TreeVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    address internal constant TRADER = address(0xA9E47);
    address internal constant FIXER = address(0xF1C5);
    address internal constant WATCHER = address(0x7A1E7);
    address internal constant SIGNER = address(0x516E);

    Net internal n;
    Policy internal p;
    Tree internal t;
    bool internal live;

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
        if (block.chainid != 1 && block.chainid != 11155111) return;
        live = true;
        n = _net();
        p = _policy(n.mainnet);
        Actors memory a = Actors(address(this), WATCHER, TRADER, FIXER, SIGNER, SIGNER, SIGNER);
        t = _build(n, p, a, keccak256("fork-test"));
        _fundUsdc(address(t.traderAccount), 50_000_000);
    }

    function _fundUsdc(address to, uint256 amount) internal {
        if (n.mainnet) {
            vm.prank(0x37305B1cD40574E4C5Ce33f8e8306Be057fD7341);
        } else {
            vm.prank(0x3289680dD4d6C10bb19b899729cda5eEF58AEfF1);
        }
        require(IErc20T(n.usdc).transfer(to, amount), "fund");
    }

    function _text(address resolver, string memory name, string memory key) internal view returns (string memory) {
        return EnsText.read(resolver, EnsText.encode(name), key);
    }

    function testTreeResolvesLiveRecords() public {
        vm.skip(!live);
        require(keccak256(bytes(_text(address(t.rSub), "sub.agent.root", "swapBudget"))) == keccak256(bytes(p.swapBudgetSub)), "sub swapBudget");
        require(keccak256(bytes(_text(address(t.rAgent), "agent.root", "allowedServices"))) == keccak256("inference,compute,ops,swap"), "services");
        require(keccak256(bytes(_text(address(t.rRoot), "root", "signer"))) == keccak256(bytes(_toHex(SIGNER))), "signer");
        require(t.top.getSubregistry("root") == address(t.rootReg), "root -> rootReg");
        require(t.rootReg.getSubregistry("agent") == address(t.agentReg), "agent -> agentReg");
        require(t.agentReg.getResolver("sub") == address(t.rSub), "sub resolver");
    }

    function testAgentContextRecordsResolve() public {
        vm.skip(!live);
        require(keccak256(bytes(_text(address(t.rRoot), "root", "agent-context"))) == keccak256(bytes(_agentContext("root", n.mainnet))), "root context");
        require(keccak256(bytes(_text(address(t.rAgent), "agent.root", "agent-context"))) == keccak256(bytes(_agentContext("agent.root", n.mainnet))), "agent context");
        string memory sub = _text(address(t.rSub), "sub.agent.root", "agent-context");
        string memory expected = n.mainnet
            ? "Parole sub-agent under agent.root, with the trader ParoleAccount. It may pay for services over x402 in USDC on Hedera and may trade USDC and WETH on Ethereum mainnet through Uniswap. allowedServices, budget and swapBudget set what it may spend, and every spend is also checked against agent.root and root. The watcher can set quarantined, which shrinks those limits."
            : "Parole sub-agent under agent.root, with the trader ParoleAccount. It may pay for services over x402 in USDC on Hedera and may trade USDC and WETH on Sepolia through Uniswap. allowedServices, budget and swapBudget set what it may spend, and every spend is also checked against agent.root and root. The watcher can set quarantined, which shrinks those limits.";
        require(keccak256(bytes(sub)) == keccak256(bytes(expected)), "sub context");
        require(bytes(_text(address(t.rSub), "sub.agent.root", "agent-endpoint[mcp]")).length == 0, "no endpoint");
    }

    function testWatcherCanQuarantineButNotRaiseBudget() public {
        vm.skip(!live);
        bytes memory dns = EnsText.encode("sub.agent.root");
        vm.prank(WATCHER);
        t.rSub.setText(dns, "quarantined", "news:abc");
        require(keccak256(bytes(_text(address(t.rSub), "sub.agent.root", "quarantined"))) == keccak256("news:abc"), "quarantined");
        vm.prank(WATCHER);
        (bool ok,) = address(t.rSub).call(abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "swapBudget", "999999999999")));
        require(!ok, "watcher raised the budget");
    }

    function testOwnerCanSwapTheWatcher() public {
        vm.skip(!live);
        address next = address(0x7A1E8);
        bytes memory setter = abi.encodeCall(IEnsPermissionedResolver.setText, ("", "quarantined", ""));
        vm.recordLogs();
        t.rSub.grantSetterRoles(setter, next);
        TreeVm.Log[] memory logs = vm.getRecordedLogs();
        require(logs.length == 1 && address(uint160(uint256(logs[0].topics[2]))) == next, "grant event");
        uint256 resource = uint256(logs[0].topics[1]);
        (, uint256 granted) = abi.decode(logs[0].data, (uint256, uint256));
        RolesT(address(t.rSub)).revokeRoles(resource, granted, WATCHER);
        bytes memory dns = EnsText.encode("sub.agent.root");
        vm.prank(WATCHER);
        (bool oldOk,) = address(t.rSub).call(abi.encodeCall(IEnsPermissionedResolver.setText, (dns, "quarantined", "x")));
        require(!oldOk, "old watcher still writes");
        vm.prank(next);
        t.rSub.setText(dns, "quarantined", "news:new");
        require(keccak256(bytes(_text(address(t.rSub), "sub.agent.root", "quarantined"))) == keccak256("news:new"), "new watcher");
    }

    function testRegistrarRefusesStrangersAndRicherChildren() public {
        vm.skip(!live);
        vm.prank(address(0xBAD));
        (bool ok,) = address(t.registrar).call(
            abi.encodeCall(
                MandateRegistrar.registerChild,
                (address(t.agentReg), address(t.rootReg), "agent", "evil", address(0xBAD), address(0), 1, uint64(block.timestamp + 1 days))
            )
        );
        require(!ok, "stranger minted");
        (ok,) = address(t.registrar).call(
            abi.encodeCall(
                MandateRegistrar.registerChild,
                (address(t.agentReg), address(t.rootReg), "agent", "rich", address(this), address(t.rSub), type(uint64).max, uint64(block.timestamp + 1 days))
            )
        );
        require(!ok, "child richer than parent");
    }

    function testDryRunReadsTheLiveTree() public {
        vm.skip(!live);
        (ParoleLedger.Reason reason,,) = t.ledger.check(address(t.traderAccount), 1_000_000, n.usdc, n.weth);
        require(reason == ParoleLedger.Reason.Ok, "dry run ok");
        (reason,,) = t.ledger.check(address(t.traderAccount), 1_000_000_000_000, n.usdc, n.weth);
        require(reason == ParoleLedger.Reason.OverMaxPerCall, "over max");
    }

    function testRealBuyThroughTheApiProxy() public {
        vm.skip(!live);
        uint256 amountIn = 1_000_000;
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(address(t.traderAccount), amountIn, uint256(1), abi.encodePacked(n.usdc, uint24(500), n.weth), false, new uint256[](0));
        bytes memory call_ = abi.encodeWithSignature(
            "execute(address,address,uint256,bytes,bytes[],uint256)",
            n.routerApi, n.usdc, amountIn, hex"00", inputs, block.timestamp + 600
        );
        vm.prank(TRADER);
        uint256 got = t.traderAccount.swap(n.apiProxy, n.usdc, n.weth, amountIn, 1, call_);
        require(got > 0, "no WETH");
        require(IErc20T(n.usdc).allowance(address(t.traderAccount), n.apiProxy) == 0, "approval left");
        require(t.ledger.spent(keccak256(abi.encode(bytes32(0), keccak256("root")))) == amountIn, "root charged");
    }

    function testQuarantineShrinksTradesOnChain() public {
        vm.skip(!live);
        vm.prank(WATCHER);
        t.rSub.setText(EnsText.encode("sub.agent.root"), "quarantined", "news:pump");
        (ParoleLedger.Reason reason, string memory blocker,) =
            t.ledger.check(address(t.traderAccount), _parse(p.quarantineSwapMax) + 1, n.usdc, n.weth);
        require(reason == ParoleLedger.Reason.Quarantined, "big trade quarantined");
        require(keccak256(bytes(blocker)) == keccak256("sub.agent.root"), "blocker");
        (reason,,) = t.ledger.check(address(t.traderAccount), _parse(p.quarantineSwapMax), n.usdc, n.weth);
        require(reason == ParoleLedger.Reason.Ok, "small trade still allowed");
    }

    function _sellCall(uint256 amountIn) internal view returns (bytes memory) {
        bytes[] memory inputs = new bytes[](1);
        inputs[0] = abi.encode(address(t.traderAccount), amountIn, uint256(1), abi.encodePacked(n.weth, uint24(500), n.usdc), false, new uint256[](0));
        return abi.encodeWithSignature(
            "execute(address,address,uint256,bytes,bytes[],uint256)",
            n.routerApi, n.weth, amountIn, hex"00", inputs, block.timestamp + 600
        );
    }

    function testMainnetSellIsPriceCheckedByChainlink() public {
        vm.skip(!live || !n.mainnet);
        IWethT(n.weth).deposit{value: 0.01 ether}();
        require(IErc20T(n.weth).transfer(address(t.traderAccount), 0.01 ether), "fund weth");

        vm.prank(TRADER);
        uint256 got = t.traderAccount.swap(n.apiProxy, n.weth, n.usdc, 0.0001 ether, 1, _sellCall(0.0001 ether));
        require(got > 0, "no USDC");
        uint256 charged = t.ledger.spent(keccak256(abi.encode(bytes32(0), keccak256("root"))));
        require(charged > 0 && charged <= 1_000_000, "small sell charged at its oracle value");

        vm.prank(TRADER);
        (bool ok, bytes memory ret) = address(t.traderAccount).call(
            abi.encodeCall(ParoleAccount.swap, (n.apiProxy, n.weth, n.usdc, 0.005 ether, 1, _sellCall(0.005 ether)))
        );
        require(!ok, "an oversized sell went through");
        require(bytes4(ret) == ParoleLedger.Refused.selector, "refused by the mandate");
    }

    function testRevokingRootStopsTrading() public {
        vm.skip(!live);
        t.top.unregister(uint256(keccak256("root")));
        (ParoleLedger.Reason reason, string memory blocker,) = t.ledger.check(address(t.traderAccount), 1_000_000, n.usdc, n.weth);
        require(reason == ParoleLedger.Reason.Expired, "revoked");
        require(keccak256(bytes(blocker)) == keccak256("root"), "root blocks");
    }
}
