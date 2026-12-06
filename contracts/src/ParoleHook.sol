pragma solidity ^0.8.20;

import "./ParoleV4.sol";
import "./ParoleLedger.sol";

interface IParoleValuer {
    function valueOf(address token, uint256 amount) external view returns (bool known, uint256 value);
}

contract ParoleHook is IV4Hooks {
    enum Policy {
        Unset,
        Open,
        AgentsOnly
    }

    uint160 public constant FLAGS = V4Hooks.BEFORE_INITIALIZE_FLAG | V4Hooks.BEFORE_SWAP_FLAG;

    address public immutable POOL_MANAGER;
    ParoleLedger public immutable LEDGER;

    address public owner;
    mapping(address => bool) public trustedRouter;
    mapping(bytes32 => Policy) public policyOf;

    event OwnershipTransferred(address indexed previous, address indexed next);
    event RouterTrusted(address indexed router, bool trusted);
    event PolicySet(bytes32 indexed poolId, Policy policy);
    event PoolOpened(bytes32 indexed poolId, Policy policy);
    event MandateHeld(bytes32 indexed poolId, address indexed account, uint256 value);

    error HookAddressMismatch(address hook);
    error NotOwner();
    error ZeroOwner();
    error NotPoolManager();
    error NotThisHook();
    error BadPolicy();
    error PoolNotRegistered(bytes32 poolId);
    error AgentsOnlyPool(bytes32 poolId, address swapper);
    error ExactOutputRefused(address account);
    error UnpricedTrade(address account, address token);
    error AgentQuarantined(address account, string blocker, string detail);
    error OverMandate(address account, ParoleLedger.Reason reason, string blocker, string detail);

    modifier onlyOwner() {
        if (msg.sender != owner) revert NotOwner();
        _;
    }

    modifier onlyPoolManager() {
        if (msg.sender != POOL_MANAGER) revert NotPoolManager();
        _;
    }

    constructor(address poolManager, ParoleLedger ledger, address owner_, address[] memory routers) {
        if (uint160(address(this)) & V4Hooks.ALL_HOOK_MASK != FLAGS) revert HookAddressMismatch(address(this));
        if (owner_ == address(0)) revert ZeroOwner();
        POOL_MANAGER = poolManager;
        LEDGER = ledger;
        owner = owner_;
        emit OwnershipTransferred(address(0), owner_);
        for (uint256 i = 0; i < routers.length; i++) {
            trustedRouter[routers[i]] = true;
            emit RouterTrusted(routers[i], true);
        }
    }

    function transferOwnership(address next) external onlyOwner {
        if (next == address(0)) revert ZeroOwner();
        emit OwnershipTransferred(owner, next);
        owner = next;
    }

    function setTrustedRouter(address router, bool trusted) external onlyOwner {
        trustedRouter[router] = trusted;
        emit RouterTrusted(router, trusted);
    }

    function setPolicy(PoolKey calldata key, Policy policy) external onlyOwner {
        if (key.hooks != address(this)) revert NotThisHook();
        if (policy == Policy.Unset) revert BadPolicy();
        bytes32 id = V4Hooks.poolId(key);
        policyOf[id] = policy;
        emit PolicySet(id, policy);
    }

    function poolId(PoolKey calldata key) external pure returns (bytes32) {
        return V4Hooks.poolId(key);
    }

    function swapperOf(address sender) public view returns (address) {
        if (!trustedRouter[sender]) return address(0);
        (bool ok, bytes memory ret) = sender.staticcall(abi.encodeCall(IMsgSender.msgSender, ()));
        if (!ok || ret.length < 32) return address(0);
        uint256 word = abi.decode(ret, (uint256));
        if (word >> 160 != 0) return address(0);
        return address(uint160(word));
    }

    function beforeInitialize(address sender, PoolKey calldata key, uint160) external onlyPoolManager returns (bytes4) {
        if (sender != owner) revert NotOwner();
        bytes32 id = V4Hooks.poolId(key);
        Policy policy = policyOf[id];
        if (policy == Policy.Unset) revert PoolNotRegistered(id);
        emit PoolOpened(id, policy);
        return IV4Hooks.beforeInitialize.selector;
    }

    function beforeSwap(address sender, PoolKey calldata key, SwapParams calldata params, bytes calldata)
        external
        onlyPoolManager
        returns (bytes4, int256, uint24)
    {
        bytes32 id = V4Hooks.poolId(key);
        address swapper = swapperOf(sender);
        if (swapper == address(0) || bytes(LEDGER.nameOf(swapper)).length == 0) {
            if (policyOf[id] == Policy.AgentsOnly) revert AgentsOnlyPool(id, swapper);
        } else {
            _holdToMandate(id, swapper, key, params);
        }
        return (IV4Hooks.beforeSwap.selector, 0, 0);
    }

    function _holdToMandate(bytes32 id, address account, PoolKey calldata key, SwapParams calldata params) internal {
        if (params.amountSpecified >= 0) revert ExactOutputRefused(account);
        (address tokenIn, address tokenOut) =
            params.zeroForOne ? (key.currency0, key.currency1) : (key.currency1, key.currency0);
        (bool known, uint256 value) = IParoleValuer(account).valueOf(tokenIn, uint256(-params.amountSpecified));
        if (!known) revert UnpricedTrade(account, tokenIn);
        (ParoleLedger.Reason reason, string memory blocker, string memory detail) =
            LEDGER.check(account, value, tokenIn, tokenOut);
        if (reason == ParoleLedger.Reason.Quarantined) revert AgentQuarantined(account, blocker, detail);
        if (reason != ParoleLedger.Reason.Ok) revert OverMandate(account, reason, blocker, detail);
        emit MandateHeld(id, account, value);
    }
}
