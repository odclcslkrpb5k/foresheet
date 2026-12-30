# Foresheet

A text editor for Linux (X11), in Rust.

On a ship, the foresheet is the rope that controls the foresail; at the press, a sheet is what comes out.

In priority order, it aims for:

1. **Never losing text,** whatever crashes, fills up or writes the file meanwhile.
2. **Opening at once.**
3. **Typing without delay,** in large files and with thousands of carets.
4. **Showing what changed in git,** rightly and as it happens.
5. **Large files** that stay usable.

**Status: begun.** It shows one file, and cannot change it. [The plan](docs/plan.md) has the design, the milestones, and what is still open.

It follows the [Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript) and is built on
[paranoid-ui](https://github.com/odclcslkrpb5k/paranoid-ui).

## Use

```sh
foresheet FILE[:LINE[:COLUMN]]
```

`foresheet --until-shown FILE` ends once the text is on the screen, and prints when that was, for measurements.

## Development

Only Docker is needed.

```sh
docker compose run --build --rm check          # the gate
docker compose run --build --rm prove-checks   # plants a bug for each check
docker compose run --build --rm supply-chain   # advisories
```

`tools/desktop-bench open` and `tools/desktop-bench keys` time Foresheet, Mousepad and Sublime Text on the desktop they are run on.

## License

MIT.
