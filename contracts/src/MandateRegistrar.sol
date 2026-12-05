pragma solidity ^0.8.20;

interface IENSRegistry {
    function register(
        string calldata label,
        address owner,
        address registry,
        address resolver,
        uint256 roleBitmap,
        uint64 expiry
    ) external returns (uint256 tokenId);

    function getStatus(uint256 anyId) external view returns (uint8);
    function getExpiry(uint256 anyId) external view returns (uint64);
    function getResolver(string calldata label) external view returns (address);
    function getSubregistry(string calldata label) external view returns (address);
}

interface IENSResolver {
    function text(bytes32 node, string calldata key) external view returns (string memory);
}

contract MandateRegistrar {
    uint256 private constant ROLE_SET_SUBREGISTRY = 1 << 20;
    uint256 private constant ROLE_SET_SUBREGISTRY_ADMIN = (1 << 20) << 128;
    uint256 private constant ROLE_SET_RESOLVER = 1 << 24;
    uint256 private constant ROLE_SET_RESOLVER_ADMIN = (1 << 24) << 128;

    uint256 public constant MANDATE_ROLE_BITMAP =
        ROLE_SET_SUBREGISTRY |
        ROLE_SET_SUBREGISTRY_ADMIN |
        ROLE_SET_RESOLVER |
        ROLE_SET_RESOLVER_ADMIN;

    uint8 private constant STATUS_AVAILABLE = 0;

    IENSRegistry public immutable REGISTRY;

    address public owner;

    mapping(address => mapping(uint256 => bytes32)) public parentNodeFor;
    mapping(address => bool) public minters;

    event MinterSet(address indexed minter, bool allowed);
    event OwnershipTransferred(address indexed next);
    event ParentBound(address indexed parentRegistry, uint256 indexed parentLabelhash, bytes32 parentNode);
    event MandateRegistered(
        address indexed targetRegistry,
        string label,
        address owner,
        address resolver,
        uint64 expiry,
        uint64 budget,
        uint256 tokenId
    );

    error NotOwner();
    error NotMinter();
    error WrongRegistry(address expected, address given);
    error ParentNotBound();
    error ParentExpired();
    error ParentResolverUnset();
    error BadBudgetRecord();
    error BudgetExceedsParent(uint64 budget, uint64 parentBudget);
    error ExpiryExceedsParent(uint64 expiry, uint64 parentExpiry);
    error ExpiryNotFuture();
    error NameNotAvailable();
    error InvalidOwner();

    modifier onlyOwner() {
        if (msg.sender != owner) revert NotOwner();
        _;
    }

    constructor(IENSRegistry registry) {
        REGISTRY = registry;
        owner = msg.sender;
    }

    function setMinter(address minter, bool allowed) external onlyOwner {
        minters[minter] = allowed;
        emit MinterSet(minter, allowed);
    }

    function transferOwnership(address next) external onlyOwner {
        owner = next;
        emit OwnershipTransferred(next);
    }

    function bindParent(address parentRegistry, string calldata parentLabel, bytes32 parentNode)
        external
        onlyOwner
    {
        uint256 labelhash = uint256(keccak256(bytes(parentLabel)));
        parentNodeFor[parentRegistry][labelhash] = parentNode;
        emit ParentBound(parentRegistry, labelhash, parentNode);
    }

    function registerChild(
        address targetRegistry,
        address parentRegistry,
        string calldata parentLabel,
        string calldata label,
        address nameOwner,
        address resolver,
        uint64 budget,
        uint64 expiry
    ) external returns (uint256 tokenId) {
        if (msg.sender != owner && !minters[msg.sender]) revert NotMinter();
        uint256 parentLabelhash = uint256(keccak256(bytes(parentLabel)));
        bytes32 parentNode = parentNodeFor[parentRegistry][parentLabelhash];
        if (parentNode == bytes32(0)) revert ParentNotBound();

        uint64 parentExpiry = IENSRegistry(parentRegistry).getExpiry(parentLabelhash);
        if (parentExpiry <= uint64(block.timestamp)) revert ParentExpired();
        if (expiry > parentExpiry) revert ExpiryExceedsParent(expiry, parentExpiry);
        if (expiry <= uint64(block.timestamp)) revert ExpiryNotFuture();
        if (nameOwner == address(0)) revert InvalidOwner();

        address wired = IENSRegistry(parentRegistry).getSubregistry(parentLabel);
        if (wired != targetRegistry) revert WrongRegistry(wired, targetRegistry);

        address parentResolver = IENSRegistry(parentRegistry).getResolver(parentLabel);
        if (parentResolver == address(0)) revert ParentResolverUnset();
        uint64 parentBudget = _parseBudget(IENSResolver(parentResolver).text(parentNode, "budget"));
        if (budget > parentBudget) revert BudgetExceedsParent(budget, parentBudget);

        if (IENSRegistry(targetRegistry).getStatus(uint256(keccak256(bytes(label)))) != STATUS_AVAILABLE) {
            revert NameNotAvailable();
        }

        tokenId = IENSRegistry(targetRegistry).register(
            label, nameOwner, address(0), resolver, MANDATE_ROLE_BITMAP, expiry
        );
        emit MandateRegistered(targetRegistry, label, nameOwner, resolver, expiry, budget, tokenId);
    }

    function _parseBudget(string memory raw) internal pure returns (uint64) {
        bytes memory b = bytes(raw);
        if (b.length == 0 || b.length > 20) revert BadBudgetRecord();
        uint64 out = 0;
        for (uint256 i = 0; i < b.length; i++) {
            uint8 c = uint8(b[i]);
            if (c < 48 || c > 57) revert BadBudgetRecord();
            out = out * 10 + (c - 48);
        }
        return out;
    }
}
