# BIMCraft credits

Thank you to [BIMCraft](https://github.com/IPedrax/BIMCraft) and its contributors. This page traces
the work we integrated through [2c5f7b499]. The OpenArchiStudio links show what changed here.
The BIMCraft links credit the source work. They identify specific contributions to each feature.
The full history, including further edits and co-authors, remains in Git.

See [NOTICE](../NOTICE) for license and copyright information and the
[attribution guide](bimcraft.md#crediting-bimcraft-work) for new changes.

## Shared history

The original code descends from BIMCraft [59b9c9b62]. These early changes already carry
their original authors in OpenArchiStudio's history.

- **Russian translation and Archicad workspace.** streletskiy contributed [fd4647b65], [0e4bdb073], [f7726d138], [30513488a]
  and brought them together in [c33c17f88].
- **Project Browser.** dronov-dmitry contributed click behavior, catalog updates and tests
  ([d1f575fae], [44c031f50], [36c970ce2], [f67b4dbd6], [194ddc4f4]). dansity contributed browser organization,
  drag feedback, menu fixes and translations ([d0a67d19d], [dbfa54bfd], [117e56d4e], [f588e668a], [a904edaae]).
  streletskiy integrated this work with the workspace in [384565a6f].

## Library integration

OpenArchiStudio [7bee97435] first linked the engine at [5a39982d7].
[bd5878866] updated the submodule and lockfiles to [a8fe4fe8f]
([BIMCraft 1.0.0 update](https://github.com/IPedrax/BIMCraft/compare/5a39982d7ca2af47a4972fec439d1b66e6d9bfe3...a8fe4fe8faab19ce33f98b0002a38004ab3d821c)).
The authors below wrote the library code. The local commits connect the application to that code.

### Geometry and display

| Feature | OpenArchiStudio | BIMCraft authors and source commits |
| --- | --- | --- |
| Plan points, colors, wall axes and arc sweeps | [7bee97435] | IPedrax [25c098ca2], [52434232c] |
| Similarity transforms, selection boxes and edge grips | [7bee97435] | brigster98 [0da96c496] · Emiliano Capasso [5335bceb9] · dansity [06d8d8c28] |
| Ray intersections and removal of retraced edges after clipping | [7bee97435] | dansity [0215930b1], [6a31122dc] |
| Roof faces and slopes around courtyards | [7bee97435] | IPedrax [740f1f490], [fa137f9b7] |
| Constrained triangulation, scattered points and grid performance | [7bee97435] | [emilianocapasso](https://github.com/emilianocapasso) [1ab0da3f9] · dansity [fb981dbff], [6fa9672fb] |
| Ring edges, perimeter, containment, corners, expansion, convex hull, clipping and bounds | [7aa4c55c0] | IPedrax [25c098ca2], [d00a0a1cd], [52434232c] · dansity [ac33e552e] |
| Section box edges, grips, face movement and minimum size | [f447cc77f] | Fabio Nascimento [de135adc9] |
| Point cloud drawing limit and eye-dome lighting | [f447cc77f] | Fabio Nascimento [fde7e9e23] · Michal Paal [836d47f75], [36110ea8f] |
| 3D points, edge color and depth tolerance for markers | [f447cc77f] | IPedrax [25c098ca2] · Emiliano Capasso [244093e0d] |

### Project data, drawings and maps

| Feature | OpenArchiStudio | BIMCraft authors and source commits |
| --- | --- | --- |
| Element IDs and GUIDs | [7bee97435] | dansity [191b2cb55] |
| Units, signs, rounding and translation catalogs | [7bee97435], [c0daf5cf9] | IPedrax [fb81f8697] · dronov-dmitry [3aaa1cb52] · dansity [2a5bbc120], [40373295e] |
| DXF reader, block and polyline elevations, leaders and multileaders | [7bee97435] | Fabio Nascimento [4a5c5b1d4] · Juan Moreno [a65aa78aa], [2cc4f94fe] · Joel Mayer [c0042d1eb] |
| Map placement, bounding boxes and coordinate reference systems | [7bee97435] | PolyglotOpenStreetMap [42b0d699e] · dansity [8e55424c6] |
| Tile coverage, Overpass queries, coordinate parsing and UTM zones | [38a333ee9] | PolyglotOpenStreetMap [42b0d699e] |
| Offline world map, place search and survey system suggestions | [2c5f7b499] | dansity [8e55424c6] · Polyglot [5005597d0] |

## Local adaptations

These changes drew on upstream code, tests or implementation ideas. Some were later replaced by
direct library calls, including the triangulation work above.

| Feature | OpenArchiStudio | BIMCraft authors and source commits |
| --- | --- | --- |
| Temporary wall dimensions and selection copying | [7950327bc] | dansity [1f429dcf1] · Vincenzo Panasiti [55746ca32] |
| Triangle lookup in 3D, terrain triangulation and drag previews | [7950327bc] | dansity [d61d0566d], [6fa9672fb], [170e1cbcf] |
| Retaining sheet geometry while panning and zooming | [7950327bc] | gavigny [9db95e176] |
| Local shadow updates and directional shadow filtering | [7950327bc], [6d9ffa6f9] | brigster98 [235662744], [5d5de80bf] |
| Move preview bounds from 3D scene spans | [94ef1922c] | dansity [53731480e] |
| Nonblocking 3D picking and regression tests | [c1ecab3a2] | Emiliano Capasso [2578c5c18] |
| Clicks during slow frames and frame pacing | [70bcc86f8] | dronov-dmitry [d501ad39f] |
| Selective schedule row updates and invalidation | [fcb46d0d5] | dansity [6d0a16ba7], [8e0ddff99], [2d796ef4d] · brigster98 [780067904] |
| Background scene updates, incremental meshes and GPU uploads | [3da95179e] | dansity [493aae1a0], [b968898ce], [9c046a4c0], [00132d564], [1672d768e] |
| Caching shaped surfaces, picking points and drawing height labels | [89de48fc0] | dansity [9c7a047a3] · brigster98 [8e33c9669], [2d274faea] |
| Optimizing CI dependencies and the exception for the plugin interpreter | [43c521984] | IPedrax [49d4ccf3a], [d750b44ba] |

The source for [89de48fc0] included an earlier version of
[brigster98’s PR #1226](https://github.com/IPedrax/BIMCraft/pull/1226).
The two commits cited at the time ([25541067f] and [3171ead92]) list Claude as the Git author.
The corresponding commits on BIMCraft’s `main` credit brigster98 [8e33c9669], [2d274faea].

[2c5f7b499]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/2c5f7b499db395e90d8b6c1d04d6279b3b2a411e
[59b9c9b62]: https://github.com/IPedrax/BIMCraft/commit/59b9c9b6265d4d59e5aefaf8dcb5c8f3561a65e1
[fd4647b65]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/fd4647b65a2b0ba949878abf7a9c7107b4dca727
[0e4bdb073]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/0e4bdb073747f9b44300b64afb18d2245add4d6c
[f7726d138]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/f7726d138bd8dc8bf65dd13322b6cb1b527ae234
[30513488a]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/30513488a42d725548cd6e09d25f06f0ce56db50
[c33c17f88]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/c33c17f88d50320416b6e6a076f696153d8df257
[d1f575fae]: https://github.com/IPedrax/BIMCraft/commit/d1f575fae64d9aeb9ec6accff1b142e10708796d
[44c031f50]: https://github.com/IPedrax/BIMCraft/commit/44c031f5090ee37f35bb9ee5c950f25bff6c0503
[36c970ce2]: https://github.com/IPedrax/BIMCraft/commit/36c970ce246f31ee2263ceb544c33fc29346f220
[f67b4dbd6]: https://github.com/IPedrax/BIMCraft/commit/f67b4dbd6f8ac29fc4a00e232ded7b61a6bc8673
[194ddc4f4]: https://github.com/IPedrax/BIMCraft/commit/194ddc4f495a1a7dec57dfe25540cbbfd51b37e1
[d0a67d19d]: https://github.com/IPedrax/BIMCraft/commit/d0a67d19d97ac28aecef6960a05f6762ce35829a
[dbfa54bfd]: https://github.com/IPedrax/BIMCraft/commit/dbfa54bfd6fe4845390a45a2da9f8301e1a84a5f
[117e56d4e]: https://github.com/IPedrax/BIMCraft/commit/117e56d4ed84c6499facb83ee26ad5ed391b2aad
[f588e668a]: https://github.com/IPedrax/BIMCraft/commit/f588e668a8ee0800811d9a359a73c2ecdf702d4b
[a904edaae]: https://github.com/IPedrax/BIMCraft/commit/a904edaae750a122ca91daae6e60b9e7e0a09497
[384565a6f]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/384565a6ff02f4a3b10778b2ce85b277fe3d6312
[7bee97435]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/7bee9743531a8fcdc31ce7f2e1d1a8cb1784e8e2
[5a39982d7]: https://github.com/IPedrax/BIMCraft/commit/5a39982d7ca2af47a4972fec439d1b66e6d9bfe3
[bd5878866]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/bd5878866a1846a7d6642ed53dad7a81fe333e37
[a8fe4fe8f]: https://github.com/IPedrax/BIMCraft/commit/a8fe4fe8faab19ce33f98b0002a38004ab3d821c
[25c098ca2]: https://github.com/IPedrax/BIMCraft/commit/25c098ca2eba9c73de7fca96d090f53f2448cc0a
[52434232c]: https://github.com/IPedrax/BIMCraft/commit/52434232c286f504af1abd69b21b76124864d906
[0da96c496]: https://github.com/IPedrax/BIMCraft/commit/0da96c49605aa71bc441b96104196748d0f3f57c
[5335bceb9]: https://github.com/IPedrax/BIMCraft/commit/5335bceb95b0c7a32ab7f6d693904ebe2d4ec66d
[06d8d8c28]: https://github.com/IPedrax/BIMCraft/commit/06d8d8c28c401cf50d14ad07465030ee59940456
[0215930b1]: https://github.com/IPedrax/BIMCraft/commit/0215930b1c6645378c6f424232e7ea552dd47ed9
[6a31122dc]: https://github.com/IPedrax/BIMCraft/commit/6a31122dc0b665223810b605bb3224c3e1820de0
[740f1f490]: https://github.com/IPedrax/BIMCraft/commit/740f1f49057cd94d2b86821ce0a797fca91e1fb0
[fa137f9b7]: https://github.com/IPedrax/BIMCraft/commit/fa137f9b7bd692a3264b7d87c3557599df3ddd2f
[1ab0da3f9]: https://github.com/IPedrax/BIMCraft/commit/1ab0da3f9040377be1d11e4f5ed4e46915e9641e
[fb981dbff]: https://github.com/IPedrax/BIMCraft/commit/fb981dbffa1dc8d389f5a1847b9cdaa32938e199
[6fa9672fb]: https://github.com/IPedrax/BIMCraft/commit/6fa9672fb6029aae4f8716862cc0979dce2a84e8
[7aa4c55c0]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/7aa4c55c007bfcb22fe8f335d0bbab7e52230d21
[d00a0a1cd]: https://github.com/IPedrax/BIMCraft/commit/d00a0a1cda66313fae4c54af8c840f31f7298a0d
[ac33e552e]: https://github.com/IPedrax/BIMCraft/commit/ac33e552e18d028f6356e467c5ebde8114072608
[f447cc77f]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/f447cc77fe00a5bd7ca11ca9f892e7d10f6e1363
[de135adc9]: https://github.com/IPedrax/BIMCraft/commit/de135adc939f5ae072d215cbcf654f0d1fe88aaa
[fde7e9e23]: https://github.com/IPedrax/BIMCraft/commit/fde7e9e2358ffe13d1cd2df2af37f866d441fa3a
[836d47f75]: https://github.com/IPedrax/BIMCraft/commit/836d47f75ebf64e396bac41f6e27aac87ba0b312
[36110ea8f]: https://github.com/IPedrax/BIMCraft/commit/36110ea8f533c86f0e81c86a2e2242f39bfa7cb3
[244093e0d]: https://github.com/IPedrax/BIMCraft/commit/244093e0d09812e98b26d644707939428ffea95e
[191b2cb55]: https://github.com/IPedrax/BIMCraft/commit/191b2cb551b5af97bb4d09951e44a653c2ae6448
[c0daf5cf9]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/c0daf5cf9eaf83753a0ff1e849c9a21b26105a05
[fb81f8697]: https://github.com/IPedrax/BIMCraft/commit/fb81f8697f2a34168e49a2af746f761511bdcc12
[3aaa1cb52]: https://github.com/IPedrax/BIMCraft/commit/3aaa1cb526aa198c62cd2c7669716317ef235450
[2a5bbc120]: https://github.com/IPedrax/BIMCraft/commit/2a5bbc120cab1b1d4778bd31ff3c7487a00905f2
[40373295e]: https://github.com/IPedrax/BIMCraft/commit/40373295e47b2f4dd124de1b723e82faa707f48b
[4a5c5b1d4]: https://github.com/IPedrax/BIMCraft/commit/4a5c5b1d4b935bdd614436d12664c425ac411ab4
[a65aa78aa]: https://github.com/IPedrax/BIMCraft/commit/a65aa78aadfdf25f4ee3ae6d9499982e042dccc0
[2cc4f94fe]: https://github.com/IPedrax/BIMCraft/commit/2cc4f94fe5f8feb2299ff0899f031644aee2c609
[c0042d1eb]: https://github.com/IPedrax/BIMCraft/commit/c0042d1eb8adc9deb06a9375e926f59fad16cbe1
[42b0d699e]: https://github.com/IPedrax/BIMCraft/commit/42b0d699e53024ced347aca6b0d37fd51f50fad5
[8e55424c6]: https://github.com/IPedrax/BIMCraft/commit/8e55424c6a84930f9ed18d07c91209e1fbae4b81
[38a333ee9]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/38a333ee973d10b3554367f125ee3957b2ad0a25
[5005597d0]: https://github.com/IPedrax/BIMCraft/commit/5005597d077d272397c182f7453c745d435f5bde
[7950327bc]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/7950327bceebfd0d5bdf4712abad1c8923a5c375
[1f429dcf1]: https://github.com/IPedrax/BIMCraft/commit/1f429dcf1eae9166c2a84ad7f2c111b61cd052e9
[55746ca32]: https://github.com/IPedrax/BIMCraft/commit/55746ca32d3171b4ee373b7065fbb4eb2e43b1a4
[d61d0566d]: https://github.com/IPedrax/BIMCraft/commit/d61d0566d1dbb107aca72871473f3a960ceb8151
[170e1cbcf]: https://github.com/IPedrax/BIMCraft/commit/170e1cbcf92424ac70cbcb95c4c24214216a468c
[9db95e176]: https://github.com/IPedrax/BIMCraft/commit/9db95e17646c7274a9879ee24e4e8163b443fcb5
[6d9ffa6f9]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/6d9ffa6f9c623f7bb333dcc74d4e5e30d1d20b4e
[235662744]: https://github.com/IPedrax/BIMCraft/commit/23566274478ea4113f14b28e3e82a0ba62c54f3d
[5d5de80bf]: https://github.com/IPedrax/BIMCraft/commit/5d5de80bf56dea8d97735bb8984518d7dc824c02
[94ef1922c]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/94ef1922c8816dc6b59ddb7c2082c920d9acf85c
[53731480e]: https://github.com/IPedrax/BIMCraft/commit/53731480ee5f927b63909f813e60a7369693a6b1
[c1ecab3a2]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/c1ecab3a216a47e46da41051cd864072887b49f4
[2578c5c18]: https://github.com/IPedrax/BIMCraft/commit/2578c5c18048a9088e0d25add4fa4aa0ee1f8dd6
[70bcc86f8]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/70bcc86f8b947facba69e85730b30eee11dfa29a
[d501ad39f]: https://github.com/IPedrax/BIMCraft/commit/d501ad39f61e1811b737a08e854da965c21d9007
[fcb46d0d5]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/fcb46d0d5ee8709a7e4fb52afbbd1aa7f4a57e55
[6d0a16ba7]: https://github.com/IPedrax/BIMCraft/commit/6d0a16ba79322df5ca33506cca26fa319eddd977
[8e0ddff99]: https://github.com/IPedrax/BIMCraft/commit/8e0ddff9923f93903d956871bc1507cb6574f524
[2d796ef4d]: https://github.com/IPedrax/BIMCraft/commit/2d796ef4d881480fd63dec4afda7e47376306313
[780067904]: https://github.com/IPedrax/BIMCraft/commit/7800679049ed61594a95557d653da8894e567623
[3da95179e]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/3da95179ecb64f65c9ddaed38cd34e51ca9ced90
[493aae1a0]: https://github.com/IPedrax/BIMCraft/commit/493aae1a04389a3f4871b87821802873dc6413a4
[b968898ce]: https://github.com/IPedrax/BIMCraft/commit/b968898cee3ebe28e35f23788b3e03949689a5f5
[9c046a4c0]: https://github.com/IPedrax/BIMCraft/commit/9c046a4c05e878780f8a0c1afff6c13203e86d7c
[00132d564]: https://github.com/IPedrax/BIMCraft/commit/00132d564efddc23e61a70fdd43d899b2453c8fa
[1672d768e]: https://github.com/IPedrax/BIMCraft/commit/1672d768e3a4feccbfcc6a6da0f99898d9c20c12
[89de48fc0]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/89de48fc0ae5d329e9d1dc110b65c2cec3f52474
[9c7a047a3]: https://github.com/IPedrax/BIMCraft/commit/9c7a047a3172c084d7e506aad2749765402f4021
[8e33c9669]: https://github.com/IPedrax/BIMCraft/commit/8e33c9669c537d6c29b03dde3212cd9a75d44cde
[2d274faea]: https://github.com/IPedrax/BIMCraft/commit/2d274faea73b337d28c3283a3008d0c729cee48d
[43c521984]: https://github.com/OpenArchiStudio/OpenArchiStudio/commit/43c521984220d3eec92775b3c667ce757aed975d
[49d4ccf3a]: https://github.com/IPedrax/BIMCraft/commit/49d4ccf3a9709629cdfbea71f5509c33c2ca30a6
[d750b44ba]: https://github.com/IPedrax/BIMCraft/commit/d750b44badc19db35abfdea9fdba7a8af6d2eca4
[25541067f]: https://github.com/IPedrax/BIMCraft/commit/25541067f04269c4504089124e0b9da6d4e14af8
[3171ead92]: https://github.com/IPedrax/BIMCraft/commit/3171ead92ba96a18d95142113474f1eafae392b7
