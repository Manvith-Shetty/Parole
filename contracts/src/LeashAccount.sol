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
///   1. goes only to a target the owner allowed (a Universal Router, or the
///      Uniswap API's approval proxy), and lets that target take exactly
///      `amountIn` of `tokenIn` for this one call: through Permit2 for a
///      router, or by a plain approval for the proxy, reset to zero after;
///   2. runs the call as given (for example calldata from the Uniswap API),
///      without trying to understand the route;
///   3. checks the outcome from balance changes: no more than `amountIn` left,
///      at least `minOut` arrived;
///   4. asks the LeashLedger to charge the budget-asset cost against the agent's
///      ENS mandate. Any refusal (expired, quarantined, over budget, wrong
///      asset) reverts the whole trade.
///
/// Because the checks run on results, they hold for any route, pool or
/// protocol behind the target.
contract LeashAccount {
    /// How a target is allowed to take tokens.
    enum Approval {
        None,
        /// Permit2 allowance for this block only (Universal Router).
        Permit2,
        /// A plain ERC-20 approval of exactly the amount, reset after the call
        /// (the Uniswap API's proxy used with `x-permit2-disabled`).
        Direct
    }

    address public owner;
    address public agent;

    LeashLedger public immutable LEDGER;
    IPermit2Min public immutable PERMIT2;
    address public immutable BUDGET_ASSET;

    mapping(address => Approval) public targets;

    bool private _locked;

    event AgentSet(address indexed agent);
    event TargetSet(address indexed target, Approval mode);
    event Swapped(
        address indexed target,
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
    error TargetNotAllowed(address target);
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

    constructor(address owner_, address agent_, LeashLedger ledger, IPermit2Min permit2) {
        owner = owner_;
        agent = agent_;
        LEDGER = ledger;
        PERMIT2 = permit2;
        BUDGET_ASSET = ledger.BUDGET_ASSET();
        emit AgentSet(agent_);
    }

    function setAgent(address next) external onlyOwner {
        agent = next;
        emit AgentSet(next);
    }

    function setTarget(address target, Approval mode) external onlyOwner {
        targets[target] = mode;
        emit TargetSet(target, mode);
    }

    function transferOwnership(address next) external onlyOwner {
        owner = next;
    }

    function withdraw(address token, address to, uint256 amount) external onlyOwner {
        require(IERC20Min(token).transfer(to, amount), "transfer failed");
        emit Withdrawn(token, to, amount);
    }

    /// @notice Runs one trade under the agent's mandate.
    /// @param target an allowed router or proxy.
    /// @param call full calldata for the target; its recipient must be this account.
    function swap(
        address target,
        address tokenIn,
        address tokenOut,
        uint256 amountIn,
        uint256 minOut,
        bytes calldata call
    ) external onlyAgent nonReentrant returns (uint256 received) {
        if (tokenIn == tokenOut) revert SameToken();
        Approval mode = targets[target];
        if (mode == Approval.None) revert TargetNotAllowed(target);

        uint256 inBefore = _bal(tokenIn);
        uint256 outBefore = _bal(tokenOut);
        uint256 budgetBefore = _bal(BUDGET_ASSET);

        _allow(mode, target, tokenIn, amountIn);
        (bool ok, bytes memory ret) = target.call(call);
        if (!ok) revert RouterFailed(ret);
        _allow(mode, target, tokenIn, 0);

        uint256 inAfter = _bal(tokenIn);
        uint256 spentIn = inBefore > inAfter ? inBefore - inAfter : 0;
        if (spentIn > amountIn) revert SpentTooMuch(spentIn, amountIn);

        uint256 outAfter = _bal(tokenOut);
        received = outAfter > outBefore ? outAfter - outBefore : 0;
        if (received < minOut) revert ReceivedTooLittle(received, minOut);

        uint256 budgetAfter = _bal(BUDGET_ASSET);
        uint256 budgetSpent = budgetBefore > budgetAfter ? budgetBefore - budgetAfter : 0;

        LEDGER.charge(budgetSpent, tokenIn, tokenOut);
        emit Swapped(target, tokenIn, tokenOut, spentIn, received, budgetSpent);
    }

    /// @dev Grants (amount > 0) or withdraws (amount == 0) the target's right
    /// to take `token`.
    function _allow(Approval mode, address target, address token, uint256 amount) internal {
        if (mode == Approval.Permit2) {
            IERC20Min(token).approve(address(PERMIT2), amount);
            PERMIT2.approve(token, target, uint160(amount), amount == 0 ? 0 : uint48(block.timestamp));
        } else {
            IERC20Min(token).approve(target, amount);
        }
    }

    function _bal(address token) internal view returns (uint256) {
        return IERC20Min(token).balanceOf(address(this));
    }
}
