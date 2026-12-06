pragma solidity ^0.8.20;

import "../src/ParoleV4.sol";

library HookMiner {
    address internal constant CREATE2_DEPLOYER = 0x4e59b44847b379578588920cA78FbF26c0B4956C;

    error NoSalt();
    error Create2Failed();

    function find(address deployer, uint160 flags, bytes32 initCodeHash, uint256 start, uint256 tries)
        internal
        pure
        returns (bytes32 salt, address at)
    {
        bytes memory buf = abi.encodePacked(bytes1(0xff), deployer, bytes32(0), initCodeHash);
        uint256 end = start + tries;
        for (uint256 i = start; i < end; i++) {
            assembly ("memory-safe") {
                mstore(add(buf, 53), i)
            }
            at = address(uint160(uint256(keccak256(buf))));
            if (uint160(at) & V4Hooks.ALL_HOOK_MASK == flags) return (bytes32(i), at);
        }
        revert NoSalt();
    }

    function deploy(bytes32 salt, bytes memory initCode, address predicted) internal returns (address) {
        if (predicted.code.length != 0) return predicted;
        (bool ok, bytes memory ret) = CREATE2_DEPLOYER.call(abi.encodePacked(salt, initCode));
        if (!ok || ret.length != 20 || address(bytes20(ret)) != predicted || predicted.code.length == 0) {
            revert Create2Failed();
        }
        return predicted;
    }

    function sqrtPriceX96(uint256 num, uint256 den) internal pure returns (uint160) {
        return uint160(sqrt((num << 96) / den) << 48);
    }

    function sqrt(uint256 x) internal pure returns (uint256 z) {
        if (x == 0) return 0;
        z = x;
        uint256 y = (x >> 1) + 1;
        while (y < z) {
            z = y;
            y = (x / y + y) >> 1;
        }
    }
}
