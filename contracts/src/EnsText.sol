pragma solidity ^0.8.20;

library EnsText {
    bytes4 internal constant TEXT_SELECTOR = 0x59d1d43c;

    function read(address resolver, bytes memory dnsName, string memory key) internal view returns (string memory) {
        if (resolver == address(0)) return "";
        (bool ok, bytes memory ret) = resolver.staticcall(
            abi.encodeWithSignature("resolve(bytes,bytes)", dnsName, abi.encodeWithSelector(TEXT_SELECTOR, bytes32(0), key))
        );
        if (!ok || ret.length < 64) return "";
        bytes memory inner = abi.decode(ret, (bytes));
        if (inner.length < 64) return "";
        return abi.decode(inner, (string));
    }

    function prepend(string memory label, bytes memory parentDns) internal pure returns (bytes memory) {
        bytes memory l = bytes(label);
        require(l.length > 0 && l.length < 64, "bad label");
        return abi.encodePacked(uint8(l.length), l, parentDns.length == 0 ? bytes(hex"00") : parentDns);
    }

    function encode(string memory dotted) internal pure returns (bytes memory out) {
        bytes memory s = bytes(dotted);
        out = new bytes(s.length + 2);
        uint256 lenPos = 0;
        uint256 len = 0;
        for (uint256 i = 0; i < s.length; i++) {
            if (s[i] == ".") {
                require(len > 0 && len < 64, "bad label");
                out[lenPos] = bytes1(uint8(len));
                lenPos = i + 1;
                len = 0;
            } else {
                out[i + 1] = s[i];
                len++;
            }
        }
        require(len > 0 && len < 64, "bad label");
        out[lenPos] = bytes1(uint8(len));
        out[s.length + 1] = 0x00;
    }
}
