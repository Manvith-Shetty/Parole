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

    event Deployed(string what, address at);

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

        vm.startBroadcast(deployerKey);
        Tree memory t = _build(n, p, a, version);
        vm.stopBroadcast();

        emit Deployed("TopRegistry (holds root)", address(t.top));
        emit Deployed("Registry under root", address(t.rootReg));
        emit Deployed("Registry under agent.root", address(t.agentReg));
        emit Deployed("Resolver root", address(t.rRoot));
        emit Deployed("Resolver agent.root", address(t.rAgent));
        emit Deployed("Resolver sub.agent.root", address(t.rSub));
        emit Deployed("MandateRegistrar", address(t.registrar));
        emit Deployed("LeashLedger", address(t.ledger));
        emit Deployed("LeashAccount sub.agent.root (trader)", address(t.traderAccount));
        emit Deployed("LeashAccount agent.root (fixer)", address(t.fixAccount));
    }
}
