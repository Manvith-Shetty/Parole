pragma solidity ^0.8.20;

import "./ParoleTree.sol";
import "./HookMiner.sol";
import "./HookLiquidity.sol";
import "../src/ParoleHook.sol";

interface HookDeployVm {
    function envAddress(string calldata) external view returns (address);
    function envOr(string calldata, address) external view returns (address);
    function envOr(string calldata, bool) external view returns (bool);
    function envOr(string calldata, uint256) external view returns (uint256);
    function envOr(string calldata, string calldata) external view returns (string memory);
    function startBroadcast() external;
    function stopBroadcast() external;
}

interface IFeedD {
    function decimals() external view returns (uint8);
    function latestRoundData() external view returns (uint80, int256, uint256, uint256, uint80);
}

contract DeployHook is ParoleTree {
    HookDeployVm internal constant vm = HookDeployVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    address internal constant CONSOLE = 0x000000000000000000636F6e736F6c652e6c6f67;
    address internal constant FOUNDRY_DEFAULT_SENDER = 0x1804c8AB1F12E6bbf3894d4083f33e07309d1f38;

    function _show(string memory what, address at) internal view {
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,address)", what, at));
        ok;
    }

    function _showNumber(string memory what, uint256 v) internal view {
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,uint256)", what, v));
        ok;
    }

    function _showWord(string memory what, bytes32 word) internal view {
        bytes memory hexChars = "0123456789abcdef";
        bytes memory out = new bytes(66);
        out[0] = "0";
        out[1] = "x";
        for (uint256 i = 0; i < 32; i++) {
            out[2 + 2 * i] = hexChars[uint8(word[i]) >> 4];
            out[3 + 2 * i] = hexChars[uint8(word[i]) & 0x0f];
        }
        (bool ok,) = CONSOLE.staticcall(abi.encodeWithSignature("log(string,string)", what, string(out)));
        ok;
    }

    function run() external {
        Net memory n = _net();
        address pm = vm.envOr("POOL_MANAGER", n.mainnet ? V4Hooks.MAINNET_POOL_MANAGER : V4Hooks.SEPOLIA_POOL_MANAGER);
        ParoleLedger ledger = ParoleLedger(vm.envAddress("PAROLE_LEDGER"));
        require(address(ledger).code.length != 0, "DeployHook: PAROLE_LEDGER has no code");
        require(pm.code.length != 0, "DeployHook: no PoolManager on this chain");
        require(msg.sender != FOUNDRY_DEFAULT_SENDER, "DeployHook: pass --sender <address> with --account or --ledger");
        address owner_ = vm.envOr("HOOK_OWNER", msg.sender);
        require(owner_ != address(0), "DeployHook: HOOK_OWNER is zero");
        bool initPool = vm.envOr("INIT_POOL", false);
        require(!initPool || owner_ == msg.sender, "DeployHook: INIT_POOL needs HOOK_OWNER to be the --sender");

        address[] memory routers = _routers(n);
        bytes memory initCode = abi.encodePacked(type(ParoleHook).creationCode, abi.encode(pm, ledger, owner_, routers));
        uint160 flags = V4Hooks.BEFORE_INITIALIZE_FLAG | V4Hooks.BEFORE_SWAP_FLAG;
        (bytes32 salt, address predicted) = HookMiner.find(
            HookMiner.CREATE2_DEPLOYER, flags, keccak256(initCode), vm.envOr("HOOK_SALT_START", uint256(0)), 5_000_000
        );

        vm.startBroadcast();
        ParoleHook hook = ParoleHook(HookMiner.deploy(salt, initCode, predicted));
        bytes32 id;
        uint256 position;
        if (initPool) (id, position) = _initPool(n, IV4PoolManager(pm), hook, owner_);
        vm.stopBroadcast();

        _showWord("CREATE2 salt", salt);
        _show("ParoleHook", address(hook));
        _show("Hook owner", owner_);
        _show("PoolManager", pm);
        for (uint256 i = 0; i < routers.length; i++) {
            _show("Trusted router", routers[i]);
        }
        if (id != bytes32(0)) _showWord("Hooked USDC/WETH pool id", id);
        if (position != 0) _showNumber("Full-range position token id", position);
    }

    function _routers(Net memory n) internal pure returns (address[] memory routers) {
        if (n.router == n.routerApi) {
            routers = new address[](1);
            routers[0] = n.router;
        } else {
            routers = new address[](2);
            routers[0] = n.router;
            routers[1] = n.routerApi;
        }
    }

    function _initPool(Net memory n, IV4PoolManager pm, ParoleHook hook, address owner_)
        internal
        returns (bytes32 id, uint256 position)
    {
        require(n.usdc < n.weth, "DeployHook: USDC must be currency0");
        require(owner_ == msg.sender, "DeployHook: only HOOK_OWNER can register and open the pool");
        PoolKey memory key = PoolKey(
            n.usdc,
            n.weth,
            uint24(vm.envOr("POOL_FEE", uint256(500))),
            int24(int256(vm.envOr("POOL_TICK_SPACING", uint256(10)))),
            address(hook)
        );
        id = V4Hooks.poolId(key);
        bool open = keccak256(bytes(vm.envOr("POOL_POLICY", string("agents")))) == keccak256("open");
        ParoleHook.Policy policy = open ? ParoleHook.Policy.Open : ParoleHook.Policy.AgentsOnly;
        if (hook.policyOf(id) != policy) hook.setPolicy(key, policy);
        uint160 price = uint160(vm.envOr("POOL_SQRT_PRICE_X96", uint256(0)));
        if (price == 0) price = _feedPrice(n);
        pm.initialize(key, price);

        uint256 seedUsdc = vm.envOr("SEED_USDC", uint256(0));
        if (seedUsdc == 0) return (id, 0);
        address posm = vm.envOr(
            "POSITION_MANAGER",
            n.mainnet ? HookLiquidity.MAINNET_POSITION_MANAGER : HookLiquidity.SEPOLIA_POSITION_MANAGER
        );
        (uint256 liquidity, uint128 max0, uint128 max1) = HookLiquidity.sizeFromToken0(seedUsdc, price);
        position = HookLiquidity.mintFullRange(posm, n.permit2, address(pm), key, liquidity, max0, max1, owner_);
    }

    function _feedPrice(Net memory n) internal view returns (uint160) {
        require(n.wethFeed != address(0), "DeployHook: set POOL_SQRT_PRICE_X96 on this chain");
        (, int256 answer,,,) = IFeedD(n.wethFeed).latestRoundData();
        require(answer > 0, "DeployHook: bad feed");
        uint8 fd = IFeedD(n.wethFeed).decimals();
        return HookMiner.sqrtPriceX96(10 ** (18 + uint256(fd) - 6), uint256(answer));
    }
}
