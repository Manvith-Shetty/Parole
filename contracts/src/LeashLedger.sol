// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// @notice ENSv2 registry reads the ledger needs to walk a mandate path.
interface ILeashRegistry {
    function getSubregistry(string calldata label) external view returns (address);
    function getResolver(string calldata label) external view returns (address);
    function getExpiry(uint256 anyId) external view returns (uint64);
}

/// @notice ENSIP-5 text records on the per-name resolver.
interface ILeashResolver {
    function text(bytes32 node, string calldata key) external view returns (string memory);
}

/// @title LeashLedger: swap spending checked against the live ENS mandate tree.
/// @notice Every LeashAccount is bound to one agent name (e.g. sub.agent.root).
/// When the account trades, it calls `charge` with what the trade cost in the
/// budget asset. The ledger walks the name from the top registry down and
/// checks every node on the way, so a parent's limits bind all of its
/// children:
///
///   - the name is registered and not expired (a revoked or lapsed parent
///     blocks the whole subtree)
///   - it is not quarantined (`quarantined` text record empty or "0"), or,
///     while it is, the trade fits `quarantineAllows` / `quarantineMaxPerCall`
///   - `swap` is listed in `allowedServices`
///   - both tokens are listed in `allowedAssets` (no record: budget asset only)
///   - the cost is within `swapMaxPerCall`
///   - spent-so-far plus the cost is within `swapBudget`
///
/// Spend is recorded per node, so siblings draw down their shared parents.
/// Any failed check reverts the trade with an error naming the blocking name.
contract LeashLedger {
    string public constant SERVICE = "swap";

    address public owner;
    ILeashRegistry public immutable TOP_REGISTRY;
    address public immutable BUDGET_ASSET;

    /// account => top-down labels of the agent name, e.g. ["root","agent","sub"].
    mapping(address => string[]) private _labelsOf;
    /// node => budget-asset units spent through swaps by this node's subtree.
    mapping(bytes32 => uint256) public spent;
    /// token => symbol used in `allowedAssets` records.
    mapping(address => string) public symbolOf;

    enum Reason {
        Ok,
        NameMissing,
        Expired,
        Quarantined,
        ServiceNotAllowed,
        AssetNotAllowed,
        BadRecord,
        OverMaxPerCall,
        OverBudget
    }

    event AccountBound(address indexed account, string name);
    event SymbolSet(address indexed token, string symbol);
    event Charged(address indexed account, bytes32 indexed leaf, string name, uint256 amount, address tokenIn, address tokenOut);

    error NotOwner();
    error NotBound();
    error EmptyName();
    error Refused(Reason reason, string blocker, string detail);

    modifier onlyOwner() {
        if (msg.sender != owner) revert NotOwner();
        _;
    }

    constructor(ILeashRegistry topRegistry, address budgetAsset) {
        TOP_REGISTRY = topRegistry;
        BUDGET_ASSET = budgetAsset;
        owner = msg.sender;
    }

    function transferOwnership(address next) external onlyOwner {
        owner = next;
    }

    /// @notice Binds an account to the agent name it trades under.
    /// @param labelsTopDown labels from the top of the tree down, e.g. ["root","agent","sub"].
    function bindAccount(address account, string[] calldata labelsTopDown) external onlyOwner {
        if (labelsTopDown.length == 0) revert EmptyName();
        delete _labelsOf[account];
        for (uint256 i = 0; i < labelsTopDown.length; i++) {
            _labelsOf[account].push(labelsTopDown[i]);
        }
        emit AccountBound(account, nameOf(account));
    }

    function setSymbol(address token, string calldata symbol) external onlyOwner {
        symbolOf[token] = symbol;
        emit SymbolSet(token, symbol);
    }

    /// @notice Full ENS-style name of an account, leaf first ("sub.agent.root").
    function nameOf(address account) public view returns (string memory) {
        string[] storage labels = _labelsOf[account];
        if (labels.length == 0) return "";
        return _nameAt(labels, labels.length - 1);
    }

    function labelsOf(address account) external view returns (string[] memory) {
        return _labelsOf[account];
    }

    /// @notice Dry run: what `charge` would decide, without recording anything.
    function check(address account, uint256 amount, address tokenIn, address tokenOut)
        external
        view
        returns (Reason reason, string memory blocker, string memory detail)
    {
        string[] storage labels = _labelsOf[account];
        if (labels.length == 0) return (Reason.NameMissing, "", "account not bound");
        (reason, blocker, detail,) = _evaluate(labels, amount, tokenIn, tokenOut);
    }

    /// @notice Called by a bound LeashAccount after a trade. Reverts unless
    /// every node on the agent's path allows it, then records the spend.
    function charge(uint256 amount, address tokenIn, address tokenOut) external returns (bytes32 leaf) {
        string[] storage labels = _labelsOf[msg.sender];
        if (labels.length == 0) revert NotBound();

        (Reason reason, string memory blocker, string memory detail, bytes32[] memory nodes) =
            _evaluate(labels, amount, tokenIn, tokenOut);
        if (reason != Reason.Ok) revert Refused(reason, blocker, detail);

        for (uint256 i = 0; i < nodes.length; i++) {
            spent[nodes[i]] += amount;
        }
        leaf = nodes[nodes.length - 1];
        emit Charged(msg.sender, leaf, _nameAt(labels, labels.length - 1), amount, tokenIn, tokenOut);
    }

    // ---------------------------------------------------------------------

    struct Level {
        ILeashRegistry registry;
        bytes32 node;
    }

    function _evaluate(string[] storage labels, uint256 amount, address tokenIn, address tokenOut)
        internal
        view
        returns (Reason, string memory, string memory, bytes32[] memory nodes)
    {
        nodes = new bytes32[](labels.length);
        Level memory lv = Level(TOP_REGISTRY, bytes32(0));

        for (uint256 i = 0; i < labels.length; i++) {
            string memory label = labels[i];
            lv.node = keccak256(abi.encode(lv.node, keccak256(bytes(label))));
            nodes[i] = lv.node;

            if (address(lv.registry) == address(0)) {
                return (Reason.NameMissing, _nameAt(labels, i), "no registry at this level", nodes);
            }
            uint64 expiry = lv.registry.getExpiry(uint256(keccak256(bytes(label))));
            if (expiry <= block.timestamp) {
                return (Reason.Expired, _nameAt(labels, i), "expired or revoked", nodes);
            }
            address resolver = lv.registry.getResolver(label);
            if (resolver == address(0)) {
                return (Reason.NameMissing, _nameAt(labels, i), "no resolver", nodes);
            }

            (Reason r, string memory detail) =
                _checkRecords(ILeashResolver(resolver), lv.node, amount, tokenIn, tokenOut);
            if (r != Reason.Ok) return (r, _nameAt(labels, i), detail, nodes);

            if (i + 1 < labels.length) {
                lv.registry = ILeashRegistry(lv.registry.getSubregistry(label));
            }
        }
        return (Reason.Ok, "", "", nodes);
    }

    function _checkRecords(ILeashResolver resolver, bytes32 node, uint256 amount, address tokenIn, address tokenOut)
        internal
        view
        returns (Reason, string memory)
    {
        // Quarantine shrinks the mandate instead of zeroing it: while the
        // record is set, only services in `quarantineAllows` pass, and only up
        // to `quarantineMaxPerCall`. Either record missing means fully frozen.
        string memory q = resolver.text(node, "quarantined");
        if (bytes(q).length != 0 && !_eq(q, "0")) {
            if (!_csvContains(resolver.text(node, "quarantineAllows"), SERVICE)) return (Reason.Quarantined, q);
            (bool okQ, uint256 qMax) = _parseUint(resolver.text(node, "quarantineMaxPerCall"));
            if (!okQ || amount > qMax) return (Reason.Quarantined, q);
        }

        if (!_csvContains(resolver.text(node, "allowedServices"), SERVICE)) {
            return (Reason.ServiceNotAllowed, "swap not in allowedServices");
        }

        string memory assets = resolver.text(node, "allowedAssets");
        if (!_assetAllowed(assets, tokenIn)) return (Reason.AssetNotAllowed, _assetLabel(tokenIn));
        if (!_assetAllowed(assets, tokenOut)) return (Reason.AssetNotAllowed, _assetLabel(tokenOut));

        (bool okMax, uint256 maxPerCall) = _parseUint(resolver.text(node, "swapMaxPerCall"));
        if (!okMax) return (Reason.BadRecord, "swapMaxPerCall");
        if (amount > maxPerCall) return (Reason.OverMaxPerCall, "swapMaxPerCall");

        (bool okBudget, uint256 budget) = _parseUint(resolver.text(node, "swapBudget"));
        if (!okBudget) return (Reason.BadRecord, "swapBudget");
        if (spent[node] + amount > budget) return (Reason.OverBudget, "swapBudget");

        return (Reason.Ok, "");
    }

    function _assetAllowed(string memory assets, address token) internal view returns (bool) {
        if (bytes(assets).length == 0) return token == BUDGET_ASSET;
        string memory symbol = symbolOf[token];
        if (bytes(symbol).length == 0) return false;
        return _csvContains(assets, symbol);
    }

    function _assetLabel(address token) internal view returns (string memory) {
        string memory symbol = symbolOf[token];
        return bytes(symbol).length != 0 ? symbol : "unknown token";
    }

    /// @dev Name at depth i, leaf first: labels[i] . labels[i-1] ... labels[0].
    function _nameAt(string[] storage labels, uint256 depth) internal view returns (string memory out) {
        out = labels[depth];
        for (uint256 j = depth; j > 0; j--) {
            out = string.concat(out, ".", labels[j - 1]);
        }
    }

    function _eq(string memory a, string memory b) internal pure returns (bool) {
        return keccak256(bytes(a)) == keccak256(bytes(b));
    }

    /// @dev Exact, case-sensitive item match in a comma-separated list; spaces
    /// around items are ignored.
    function _csvContains(string memory csv, string memory item) internal pure returns (bool) {
        bytes memory s = bytes(csv);
        bytes memory it = bytes(item);
        if (it.length == 0) return false;
        uint256 start = 0;
        for (uint256 i = 0; i <= s.length; i++) {
            if (i == s.length || s[i] == ",") {
                uint256 a = start;
                uint256 b = i;
                while (a < b && s[a] == " ") a++;
                while (b > a && s[b - 1] == " ") b--;
                if (b - a == it.length) {
                    bool same = true;
                    for (uint256 k = 0; k < it.length; k++) {
                        if (s[a + k] != it[k]) {
                            same = false;
                            break;
                        }
                    }
                    if (same) return true;
                }
                start = i + 1;
            }
        }
        return false;
    }

    /// @dev Strict decimal parser: empty, signs, decimals or other characters fail.
    function _parseUint(string memory raw) internal pure returns (bool, uint256) {
        bytes memory b = bytes(raw);
        if (b.length == 0 || b.length > 30) return (false, 0);
        uint256 out = 0;
        for (uint256 i = 0; i < b.length; i++) {
            uint8 c = uint8(b[i]);
            if (c < 48 || c > 57) return (false, 0);
            out = out * 10 + (c - 48);
        }
        return (true, out);
    }
}
