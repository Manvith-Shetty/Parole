pragma solidity ^0.8.20;

import "./EnsText.sol";

interface IParoleRegistry {
    function getSubregistry(string calldata label) external view returns (address);
    function getResolver(string calldata label) external view returns (address);
    function getExpiry(uint256 anyId) external view returns (uint64);
}

interface IParoleResolver {
    function text(bytes32 node, string calldata key) external view returns (string memory);
}

contract ParoleLedger {
    string public constant SERVICE = "swap";

    address public owner;
    IParoleRegistry public immutable TOP_REGISTRY;
    address public immutable BUDGET_ASSET;

    mapping(address => string[]) private _labelsOf;
    mapping(bytes32 => uint256) public spent;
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

    constructor(IParoleRegistry topRegistry, address budgetAsset) {
        TOP_REGISTRY = topRegistry;
        BUDGET_ASSET = budgetAsset;
        owner = msg.sender;
    }

    function transferOwnership(address next) external onlyOwner {
        owner = next;
    }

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

    function nameOf(address account) public view returns (string memory) {
        string[] storage labels = _labelsOf[account];
        if (labels.length == 0) return "";
        return _nameAt(labels, labels.length - 1);
    }

    function labelsOf(address account) external view returns (string[] memory) {
        return _labelsOf[account];
    }

    function check(address account, uint256 amount, address tokenIn, address tokenOut)
        external
        view
        returns (Reason reason, string memory blocker, string memory detail)
    {
        string[] storage labels = _labelsOf[account];
        if (labels.length == 0) return (Reason.NameMissing, "", "account not bound");
        (reason, blocker, detail,) = _evaluate(labels, amount, tokenIn, tokenOut);
    }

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

    struct Level {
        IParoleRegistry registry;
        bytes32 node;
    }

    function _evaluate(string[] storage labels, uint256 amount, address tokenIn, address tokenOut)
        internal
        view
        returns (Reason, string memory, string memory, bytes32[] memory nodes)
    {
        nodes = new bytes32[](labels.length);
        Level memory lv = Level(TOP_REGISTRY, bytes32(0));
        bytes memory dns = "";

        for (uint256 i = 0; i < labels.length; i++) {
            string memory label = labels[i];
            lv.node = keccak256(abi.encode(lv.node, keccak256(bytes(label))));
            nodes[i] = lv.node;
            dns = EnsText.prepend(label, dns);

            if (address(lv.registry) == address(0)) {
                return (Reason.NameMissing, _nameAt(labels, i), "no registry at this level", nodes);
            }
            uint64 expiry = lv.registry.getExpiry(uint256(keccak256(bytes(label))));
            if (expiry <= block.timestamp) {
                return (Reason.Expired, _nameAt(labels, i), "expired or revoked", nodes);
            }
            address resolver = lv.registry.getResolver(label);
            if (resolver == address(0)) {
                return (Reason.Expired, _nameAt(labels, i), "expired or revoked", nodes);
            }

            (Reason r, string memory detail) = _checkRecords(resolver, dns, lv.node, amount, tokenIn, tokenOut);
            if (r != Reason.Ok) return (r, _nameAt(labels, i), detail, nodes);

            if (i + 1 < labels.length) {
                lv.registry = IParoleRegistry(lv.registry.getSubregistry(label));
            }
        }
        return (Reason.Ok, "", "", nodes);
    }

    function _checkRecords(address resolver, bytes memory dns, bytes32 node, uint256 amount, address tokenIn, address tokenOut)
        internal
        view
        returns (Reason, string memory)
    {
        string memory q = _trim(EnsText.read(resolver, dns, "quarantined"));
        if (bytes(q).length != 0 && !_eq(q, "0")) {
            if (!_csvContains(EnsText.read(resolver, dns, "quarantineAllows"), SERVICE)) return (Reason.Quarantined, q);
            (bool okQ, uint256 qMax) = _parseUint(EnsText.read(resolver, dns, "quarantineSwapMaxPerCall"));
            if (!okQ || amount > qMax) return (Reason.Quarantined, q);
        }

        if (!_csvContains(EnsText.read(resolver, dns, "allowedServices"), SERVICE)) {
            return (Reason.ServiceNotAllowed, "swap not in allowedServices");
        }

        string memory assets = EnsText.read(resolver, dns, "allowedAssets");
        if (!_assetAllowed(assets, tokenIn)) return (Reason.AssetNotAllowed, _assetLabel(tokenIn));
        if (!_assetAllowed(assets, tokenOut)) return (Reason.AssetNotAllowed, _assetLabel(tokenOut));

        (bool okMax, uint256 maxPerCall) = _parseUint(EnsText.read(resolver, dns, "swapMaxPerCall"));
        if (!okMax) return (Reason.BadRecord, "swapMaxPerCall");
        if (amount > maxPerCall) return (Reason.OverMaxPerCall, "swapMaxPerCall");

        (bool okBudget, uint256 budget) = _parseUint(EnsText.read(resolver, dns, "swapBudget"));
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

    function _nameAt(string[] storage labels, uint256 depth) internal view returns (string memory out) {
        out = labels[depth];
        for (uint256 j = depth; j > 0; j--) {
            out = string.concat(out, ".", labels[j - 1]);
        }
    }

    function _trim(string memory raw) internal pure returns (string memory) {
        bytes memory b = bytes(raw);
        uint256 a = 0;
        uint256 z = b.length;
        while (a < z && (b[a] == " " || b[a] == bytes1(0x09))) a++;
        while (z > a && (b[z - 1] == " " || b[z - 1] == bytes1(0x09))) z--;
        if (a == 0 && z == b.length) return raw;
        bytes memory out = new bytes(z - a);
        for (uint256 i = 0; i < out.length; i++) {
            out[i] = b[a + i];
        }
        return string(out);
    }

    function _eq(string memory a, string memory b) internal pure returns (bool) {
        return keccak256(bytes(a)) == keccak256(bytes(b));
    }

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
