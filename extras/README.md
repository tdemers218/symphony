# Approved extras

`approved.json` lists the extras Symphony has reviewed, each at the exact
commit that was reviewed:

```json
[{ "repo": "owner/name", "commit": "<full commit SHA>" }]
```

Symphony marks these **Approved** in Preferences → Extra tools and
installs them from that commit. To propose one, open a pull request that
adds it here. See [docs/plans/extra-tools.md](../docs/plans/extra-tools.md).
