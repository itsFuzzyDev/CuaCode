# Icons

Drawn in the terminal by `src/icons.rs`, where the terminal can.

- The provider marks are from [Lobe Icons](https://github.com/lobehub/lobe-icons),
  MIT. Each is the trademark of the company it names.
- The file, the arrow, the copy sign, the check, the brain, the wrench, the eye, the robot and
  the pointer are from [Lucide](https://lucide.dev), ISC, copyright Lucide Icons and Contributors.
- The one for subagents is drawn in `make.js`.

To make them again, with `@resvg/resvg-js`, `@lobehub/icons-static-svg` and
`lucide-static` installed beside `make.js`:

    node make.js node_modules/@lobehub/icons-static-svg/icons node_modules/lucide-static/icons .
