pragma solidity ^0.8.20;

import "./LeashTree.sol";

interface DeployVm {
    function envUint(string calldata) external view returns (uint256);
    function envAddress(string calldata) external view returns (address);
    function envOr(string calldata, address) external view returns (address);
    function envOr(string calldata, string calldata) external view returns (string memory);
    function addr(uint256) external pure returns (address);
    function startBroadcast(uint256) external;
    function stopBroadcast() external;
}

contract DeployQuarantine is LeashTree {
    DeployVm internal constant vm = DeployVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    address internal constant CONSOLE = 0x000000000000000000636F6e736F6c652e6c6f67;

    function _show(string memory what, address at) internal view {
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,address)", what, at));
        ok;
    }

    function run() external {
        uint256 deployerKey = vm.envUint("DEPLOYER_KEY");
        address deployer = vm.addr(deployerKey);
        Actors memory a = Actors({
            owner: deployer,
            watcher: vm.envAddress("WATCHER_ADDRESS"),
            trader: vm.envAddress("TRADER_ADDRESS"),
            fixer: vm.envAddress("FIXER_ADDRESS"),
            rootSigner: vm.envOr("ROOT_SIGNER", address(0)),
            agentSigner: vm.envOr("AGENT_SIGNER", address(0)),
            subSigner: vm.envOr("SUB_SIGNER", address(0))
        });
        bytes32 version = keccak256(bytes(vm.envOr("TREE_VERSION", string("leash-v2"))));
        Net memory n = _net();
        Policy memory p = _policy(n.mainnet);

        (bool shown,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,uint256)", "Deployed from block", block.number));
        shown;
        vm.startBroadcast(deployerKey);
        Tree memory t = _build(n, p, a, version);
        vm.stopBroadcast();

        _show("TopRegistry (holds root)", address(t.top));
        _show("Registry under root", address(t.rootReg));
        _show("Registry under agent.root", address(t.agentReg));
        _show("Resolver root", address(t.rRoot));
        _show("Resolver agent.root", address(t.rAgent));
        _show("Resolver sub.agent.root", address(t.rSub));
        _show("MandateRegistrar", address(t.registrar));
        _show("LeashLedger", address(t.ledger));
        _show("LeashAccount sub.agent.root (trader)", address(t.traderAccount));
        _show("LeashAccount agent.root (fixer)", address(t.fixAccount));
    }
}
