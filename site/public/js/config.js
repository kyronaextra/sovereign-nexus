/* Public configuration. Do not put secrets here.
   etherscanApiKey ships empty on purpose. A key typed on the tracker page
   stays in this browser (localStorage) and is never written back to the repo.
   hermesBaseUrl and unlockUrl are optional HTTPS placeholders. */
(function (root) {
  "use strict";
  root.JANAX402 = {
    hermesBaseUrl: "",
    unlockUrl: "",
    etherscanApiKey: "",
    token: {
      address: "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc",
      chainId: 421614,
      chainName: "Arbitrum Sepolia",
    },
    arbitrumSepoliaRpcs: [
      "https://sepolia-rollup.arbitrum.io/rpc",
      "https://arbitrum-sepolia-rpc.publicnode.com",
      "https://arbitrum-sepolia.drpc.org",
    ],
  };
})(typeof globalThis !== "undefined" ? globalThis : this);
