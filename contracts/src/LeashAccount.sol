// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import "./LeashLedger.sol";

interface IERC20Min {
    function balanceOf(address) external view returns (uint256);
    function approve(address spender, uint256 amount) external returns (bool);
    function transfer(address to, uint256 amount) external returns (bool);
}

/// @notice Permit2's allowance entry point (the Universal Router pulls tokens through it).
interface IPermit2Min {
    function approve(address token, address spender, uint160 amount, uint48 expiration) external;
}

/// @title LeashAccount: an agent's trading account that enforces its mandate.
/// @notice The account holds the funds. The agent only has a session key that
/// can call `swap`; it can't move tokens any other way. Each swap:
///
///   1. allows the router to pull exactly `amountIn` of `tokenIn`, for this
///      block only, through Permit2;
///   2. runs the router call as given (for example calldata from the Uniswap
///      API), without trying to understand the route;
///   3. checks the outcome from balance changes: no more than `amountIn` left,
///      at least `minOut` arrived;
///   4. asks the LeashLedger to charge the budget-asset cost against the agent's
///      ENS mandate. Any refusal (expired, quarantined, over budget, wrong
///      asset) reverts the whole trade.
///
/// Because the checks run on results, they hold for any route, pool or
/// protocol the router uses.
contract LeashAccount {
    address public owner;
    address public agent;

    LeashLedger public immutable LEDGER;
    address public immutable ROUTER;
    IPermit2Min public immutable PERMIT2;
    address public immutable BUDGET_ASSET;

    bool private _locked;

    event AgentSet(address indexed agent);
    event Swapped(
        address indexed tokenIn,
        address indexed tokenOut,
        uint256 amountIn,
        uint256 amountOut,
        uint256 budgetSpent
    );
    event Withdrawn(address indexed token, address indexed to, uint256 amount);

    error NotOwner();
    error NotAgent();
    error Locked();
    error SameToken();
    error RouterFailed(bytes reason);
    error SpentTooMuch(uint256 spentIn, uint256 amountIn);
    error ReceivedTooLittle(uint256 received, uint256 minOut);

    modifier onlyOwner() {
        if (msg.sender != owner) revert NotOwner();
        _;
    }

    modifier onlyAgent() {
        if (msg.sender != agent) revert NotAgent();
        _;
    }

    modifier nonReentrant() {
        if (_locked) revert Locked();
        _locked = true;
        _;
        _locked = false;
    }

    constructor(address owner_, address agent_, LeashLedger ledger, address router, IPermit2Min permit2) {
        owner = owner_;
        agent = agent_;
        LEDGER = ledger;
        ROUTER = router;
        PERMIT2 = permit2;
        BUDGET_ASSET = ledger.BUDGET_ASSET();
        emit AgentSet(agent_);
    }

    function setAgent(address next) external onlyOwner {
        agent = next;
        emit AgentSet(next);
    }

    function transferOwnership(address next) external onlyOwner {
        owner = next;
    }

    function withdraw(address token, address to, uint256 amount) external onlyOwner {
        require(IERC20Min(token).transfer(to, amount), "transfer failed");
        emit Withdrawn(token, to, amount);
    }

    /// @notice Runs one trade through the router under the agent's mandate.
    /// @param routerCall full calldata for the router; its recipient must be this account.
    function swap(address tokenIn, address tokenOut, uint256 amountIn, uint256 minOut, bytes calldata routerCall)
        external
        onlyAgent
        nonReentrant
        returns (uint256 received)
    {
        if (tokenIn == tokenOut) revert SameToken();

        uint256 inBefore = _bal(tokenIn);
        uint256 outBefore = _bal(tokenOut);
        uint256 budgetBefore = _bal(BUDGET_ASSET);

        IERC20Min(tokenIn).approve(address(PERMIT2), amountIn);
        PERMIT2.approve(tokenIn, ROUTER, uint160(amountIn), uint48(block.timestamp));

        (bool ok, bytes memory ret) = ROUTER.call(routerCall);
        if (!ok) revert RouterFailed(ret);

        PERMIT2.approve(tokenIn, ROUTER, 0, 0);
        IERC20Min(tokenIn).approve(address(PERMIT2), 0);

        uint256 inAfter = _bal(tokenIn);
        uint256 spentIn = inBefore > inAfter ? inBefore - inAfter : 0;
        if (spentIn > amountIn) revert SpentTooMuch(spentIn, amountIn);

        uint256 outAfter = _bal(tokenOut);
        received = outAfter > outBefore ? outAfter - outBefore : 0;
        if (received < minOut) revert ReceivedTooLittle(received, minOut);

        uint256 budgetAfter = _bal(BUDGET_ASSET);
        uint256 budgetSpent = budgetBefore > budgetAfter ? budgetBefore - budgetAfter : 0;

        LEDGER.charge(budgetSpent, tokenIn, tokenOut);
        emit Swapped(tokenIn, tokenOut, spentIn, received, budgetSpent);
    }

    function _bal(address token) internal view returns (uint256) {
        return IERC20Min(token).balanceOf(address(this));
    }
}
