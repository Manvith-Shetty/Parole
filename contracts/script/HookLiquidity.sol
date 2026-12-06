pragma solidity ^0.8.20;

import "../src/ParoleV4.sol";

interface IPositionManagerL {
    function poolManager() external view returns (address);
    function nextTokenId() external view returns (uint256);
    function modifyLiquidities(bytes calldata unlockData, uint256 deadline) external payable;
}

interface IErc20L {
    function approve(address spender, uint256 amount) external returns (bool);
}

interface IPermit2L {
    function approve(address token, address spender, uint160 amount, uint48 expiration) external;
}

library HookLiquidity {
    address internal constant MAINNET_POSITION_MANAGER = 0xbD216513d74C8cf14cf4747E6AaA6420FF64ee9e;
    address internal constant SEPOLIA_POSITION_MANAGER = 0x429ba70129df741B2Ca2a85BC3A2a3328e5c09b4;
    int24 internal constant MAX_TICK = 887272;
    uint8 internal constant MINT_POSITION = 0x02;
    uint8 internal constant SETTLE_PAIR = 0x0d;

    error WrongPoolManager(address positionManager);

    function fullRange(int24 spacing) internal pure returns (int24 lo, int24 hi) {
        hi = MAX_TICK - (MAX_TICK % spacing);
        lo = -hi;
    }

    function sizeFromToken0(uint256 amount0, uint160 sqrtPriceX96)
        internal
        pure
        returns (uint256 liquidity, uint128 max0, uint128 max1)
    {
        liquidity = (amount0 * sqrtPriceX96) >> 96;
        uint256 amount1 = (liquidity * sqrtPriceX96) >> 96;
        max0 = uint128(amount0 * 101 / 100 + 1);
        max1 = uint128(amount1 * 101 / 100 + 1);
    }

    function mintFullRange(
        address positionManager,
        address permit2,
        address pm,
        PoolKey memory key,
        uint256 liquidity,
        uint128 max0,
        uint128 max1,
        address recipient
    ) internal returns (uint256 tokenId) {
        if (IPositionManagerL(positionManager).poolManager() != pm) revert WrongPoolManager(positionManager);
        _allow(permit2, key.currency0, positionManager, max0);
        _allow(permit2, key.currency1, positionManager, max1);

        (int24 lo, int24 hi) = fullRange(key.tickSpacing);
        bytes[] memory params = new bytes[](2);
        params[0] = abi.encode(key, lo, hi, liquidity, max0, max1, recipient, bytes(""));
        params[1] = abi.encode(key.currency0, key.currency1);
        tokenId = IPositionManagerL(positionManager).nextTokenId();
        IPositionManagerL(positionManager).modifyLiquidities(
            abi.encode(abi.encodePacked(MINT_POSITION, SETTLE_PAIR), params), block.timestamp + 3600
        );

        _allow(permit2, key.currency0, positionManager, 0);
        _allow(permit2, key.currency1, positionManager, 0);
    }

    function _allow(address permit2, address token, address spender, uint128 amount) private {
        require(IErc20L(token).approve(permit2, amount), "HookLiquidity: approve");
        IPermit2L(permit2).approve(token, spender, uint160(amount), amount == 0 ? 0 : uint48(block.timestamp + 3600));
    }
}
