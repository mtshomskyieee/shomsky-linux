# Avatars

The SINE pane (`:sine`) and `:menu` → Theme show an avatar. Six presets ship
with the image ([ADR-0015](adr/0015-sine-brand-avatars.md)). You can import
your own from any PNG or JPEG ([ADR-0018](adr/0018-user-avatar-import.md)).

## Import from the menu

1. `:menu` → **Theme** → **+ import avatar…** (or type `:avatar import`).
2. Pick an image. The picker shows directories and png/jpg/jpeg files only.
   Type to filter; `^T` shows dotfiles.
3. The preview shows two versions side by side:
   - **cutout**: the backdrop is removed. Best for a single subject on a
     plain background.
   - **card**: the whole picture, cropped to the pane. It always works,
     including for busy scenes.

   The header rates the cutout (high / medium / low) and says why: "subject
   touches the frame edge", "cutout looks hollow", and so on. The
   recommended version is preselected.
4. `←→` chooses, type a name, `Enter` imports. The avatar becomes active
   right away and is listed under Theme with `◆`.

## From the shell or a script

```sh
:avatar                       # list presets + imports (● = active)
:avatar import ~/cat.png      # same preview screen, skipping the picker
:avatar use cat               # switch
:avatar busy cat              # add a busy pose (shown while SINE works)
:avatar rm cat                # delete

shomsky-avatar import cat.png --name cat --mode auto   # non-interactive
shomsky-avatar import cat.png --name cat --busy cat-busy.png
shomsky-avatar preview cat.png --out /tmp/p            # cutout.txt, card.txt + JSON
shomsky-avatar list
cat /engram/user/.avatars/cat/rest.txt                 # it's just text art
```

`--mode auto` (the default) picks cutout unless its confidence is low.

## Tips

- One subject, plain or softly lit backdrop, and a roughly square frame give
  the best cutouts.
- Transparent PNGs use their alpha directly (confidence is always high).
- A single image serves both poses. Add a busy pose later to make SINE react
  while it works.
- Avatars are 48×22 cells (48×44 pixels). Smaller panes scale them down at
  runtime; NO_COLOR terminals get a silhouette with the eyes punched out.

## Where things live

| Path | Contents |
|------|----------|
| `/engram/user/.avatars/<name>/rest.txt` | half-block art (required) |
| `/engram/user/.avatars/<name>/busy.txt` | optional busy pose |
| `/engram/user/.avatars/<name>/avatar.json` | source file, mode, confidence, scores |
| `/engram/user/.avatar` | active avatar name |

`SHOMSKY_AVATAR_DIR` relocates the store.
