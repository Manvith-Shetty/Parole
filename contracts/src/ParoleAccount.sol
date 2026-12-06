pragma solidity ^0.8.20;

import "./ParoleLedger.sol";

interface IERC20Min {
    function balanceOf(address) external view returns (uint256);
    function approve(address spender, uint256 amount) external returns (bool);
    function transfer(address to, uint256 amount) external returns (bool);
    function decimals() external view returns (uint8);
}

interface IPermit2Min {
    function approve(address token, address spender, uint160 amount, uint48 expiration) external;
}

interface IPriceFeed {
    function decimals() external view returns (uint8);
    function latestRoundData()
        external
        view
        returns (uint80 roundId, int256 answer, uint256 startedAt, uint256 updatedAt, uint80 answeredInRound);
}

contract ParoleAccount {
    enum Approval {
        None,
        Permit2,
        Direct
    }

    struct Asset {
        bool allowed;
        uint8 decimals;
        IPriceFeed feed;
    }

    address public owner;
    address public agent;

    ParoleLedger public immutable LEDGER;
    IPermit2Min public immutable PERMIT2;
    address public immutable BUDGET_ASSET;
    uint8 public immutable BUDGET_DECIMALS;

    mapping(address => Approval) public targets;
    mapping(address => Asset) public assets;
    address[] public assetList;

    uint16 public maxLossBps = 300;
    uint32 public maxFeedAge = 1 days;

    bool private _locked;

    event AgentSet(address indexed agent);
    event TargetSet(address indexed target, Approval mode);
    event AssetSet(address indexed token, bool allowed, address feed);
    event RiskSet(uint16 maxLossBps, uint32 maxFeedAge);
    event Swapped(
        address indexed target,
        address indexed tokenIn,
        address indexed tokenOut,
        uint256 amountIn,
        uint256 amountOut,
        uint256 charged
    );
    event Withdrawn(address indexed token, address indexed to, uint256 amount);

    error NotOwner();
    error NotAgent();
    error Locked();
    error SameToken();
    error TargetNotAllowed(address target);
    error AssetNotHeld(address token);
    error MinOutRequired();
    error RouterFailed(bytes reason);
    error SpentTooMuch(uint256 spentIn, uint256 amountIn);
    error ReceivedTooLittle(uint256 received, uint256 minOut);
    error UnexpectedOutflow(address token, uint256 lost);
    error NoPriceFeed(address token);
    error StalePrice(address token);
    error LossTooHigh(uint256 valueIn, uint256 valueOut);
    error BadRisk();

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

    constructor(address owner_, address agent_, ParoleLedger ledger, IPermit2Min permit2) {
        owner = owner_;
        agent = agent_;
        LEDGER = ledger;
        PERMIT2 = permit2;
        address budget = ledger.BUDGET_ASSET();
        BUDGET_ASSET = budget;
        uint8 d = IERC20Min(budget).decimals();
        BUDGET_DECIMALS = d;
        assets[budget] = Asset(true, d, IPriceFeed(address(0)));
        assetList.push(budget);
        emit AgentSet(agent_);
        emit AssetSet(budget, true, address(0));
    }

    function setAgent(address next) external onlyOwner {
        agent = next;
        emit AgentSet(next);
    }

    function setTarget(address target, Approval mode) external onlyOwner {
        targets[target] = mode;
        emit TargetSet(target, mode);
    }

    function setAsset(address token, bool allowed, IPriceFeed feed) external onlyOwner {
        Asset storage a = assets[token];
        if (a.decimals == 0 && !a.allowed && token != BUDGET_ASSET) {
            a.decimals = IERC20Min(token).decimals();
            assetList.push(token);
        }
        a.allowed = allowed;
        a.feed = feed;
        emit AssetSet(token, allowed, address(feed));
    }

    function setRisk(uint16 maxLossBps_, uint32 maxFeedAge_) external onlyOwner {
        if (maxLossBps_ > 10_000 || maxFeedAge_ == 0) revert BadRisk();
        maxLossBps = maxLossBps_;
        maxFeedAge = maxFeedAge_;
        emit RiskSet(maxLossBps_, maxFeedAge_);
    }

    function transferOwnership(address next) external onlyOwner {
        owner = next;
    }

    function withdraw(address token, address to, uint256 amount) external onlyOwner {
        require(IERC20Min(token).transfer(to, amount), "transfer failed");
        emit Withdrawn(token, to, amount);
    }

    function assetCount() external view returns (uint256) {
        return assetList.length;
    }

    function valueOf(address token, uint256 amount) public view returns (bool known, uint256 value) {
        Asset storage a = assets[token];
        if (address(a.feed) == address(0)) {
            if (token == BUDGET_ASSET) return (true, amount);
            return (false, 0);
        }
        (, int256 answer,, uint256 updatedAt,) = a.feed.latestRoundData();
        if (answer <= 0 || updatedAt + maxFeedAge < block.timestamp) revert StalePrice(token);
        uint8 fd = a.feed.decimals();
        value = (amount * uint256(answer) * (10 ** BUDGET_DECIMALS)) / (10 ** a.decimals) / (10 ** fd);
        return (true, value);
    }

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
        if (!assets[tokenIn].allowed) revert AssetNotHeld(tokenIn);
        if (!assets[tokenOut].allowed) revert AssetNotHeld(tokenOut);
        if (minOut == 0) revert MinOutRequired();

        uint256 n = assetList.length;
        uint256[] memory before = new uint256[](n);
        for (uint256 i = 0; i < n; i++) {
            before[i] = _bal(assetList[i]);
        }

        _allow(mode, target, tokenIn, amountIn);
        (bool ok, bytes memory ret) = target.call(call);
        if (!ok) revert RouterFailed(ret);
        _allow(mode, target, tokenIn, 0);

        uint256 spentIn;
        for (uint256 i = 0; i < n; i++) {
            address t = assetList[i];
            uint256 nowBal = _bal(t);
            if (t == tokenIn) {
                spentIn = before[i] > nowBal ? before[i] - nowBal : 0;
            } else if (t == tokenOut) {
                received = nowBal > before[i] ? nowBal - before[i] : 0;
            } else if (nowBal < before[i]) {
                revert UnexpectedOutflow(t, before[i] - nowBal);
            }
        }
        if (spentIn > amountIn) revert SpentTooMuch(spentIn, amountIn);
        if (received < minOut) revert ReceivedTooLittle(received, minOut);

        (bool knownIn, uint256 valueIn) = valueOf(tokenIn, spentIn);
        if (!knownIn) revert NoPriceFeed(tokenIn);
        (bool knownOut, uint256 valueOut) = valueOf(tokenOut, received);
        if (knownOut && valueOut * 10_000 < valueIn * (10_000 - uint256(maxLossBps))) {
            revert LossTooHigh(valueIn, valueOut);
        }

        LEDGER.charge(valueIn, tokenIn, tokenOut);
        emit Swapped(target, tokenIn, tokenOut, spentIn, received, valueIn);
    }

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
