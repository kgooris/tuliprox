# Filters in the Web UI (Templates screen)

A target only publishes what its filter lets through. The **Templates** screen builds that filter for you: you choose inputs, types,
groups and channels, and put the result in order. You do not have to write filter text or regular expressions.

A filter made here is a normal [template](./template.md) with a name. Targets point to it as `!name!`, and several targets can share it.
Everything is stored in your own configuration files, so you can still read and change it there.

## Quick start

1. Open **Templates** in the menu and press **+ New filter**.
2. **Input**: choose the target the filter is for, and keep **All inputs** or tick the ones you want.
3. **Type**: tick live channels, movies or series.
4. **Group**: tick the groups you want.
5. **Channels and order**: untick single channels you do not want, and drag the rest into order.
6. Press **Save…**, give the filter a name, check the summary and press **Save**.
7. Update the target (**Playlist > Update**, or wait for the schedule). The new list is published after that update.

> **A target that is not updated does not change.** If your `PlaylistUpdate` schedule in `config.yml` has a list of `targets`, add a new
> target to that list yourself.

## The overview

![Overview of the filters with their counts and the targets that use them](./images/filter-wizard/01-overview.png)

The table shows every filter with:

| Column | Meaning |
| --- | --- |
| Lets through | How many live channels, movies and series pass, counted on the stored playlists |
| Groups and order | "Own groups / order" when you changed names or order, otherwise "As the provider" |
| Used by targets | The targets that use the filter, or "not used" |

- **Edit**, or a click on the name, opens the filter.
- **Delete** removes the filter with its order. If targets still use it, the popup names them and the filter is taken out of them. A target
  without another filter then lets nothing through until you choose one.
- **Paste a filter…** turns an existing filter text into steps.
- "matches everything" is a warning: the filter holds a pattern that matches every name. This often comes from a `|` at the end of a pattern.

![Delete window that names the targets that use the filter](./images/filter-wizard/11-delete-in-use.png)

## The four steps

A new filter opens step by step with **Next**. In an existing filter you can go to any step. The total at the top is counted again after every
change.

### 1. Input

![Step 1: choose the target and the inputs](./images/filter-wizard/02-step-1-input.png)

**All inputs** follows the target: an input that you link later counts too. With **Only these inputs**, the groups can differ per input. An
input that is not linked to the target is greyed out; link it in **Sources** first.

### 2. Type

![Step 2: choose live channels, movies and series](./images/filter-wizard/03-step-2-type.png)

Choose live channels, movies and series, per input if you chose inputs. **All types** uses one list of groups for all of them.

### 3. Group

![Step 3: ticked groups on the left, a rule with an exception on the right](./images/filter-wizard/04-step-3-groups.png)

The left column, **Select groups**, lists the groups of the provider. If there is more than one input or type, buttons above the columns
switch between them.

- Tick a group to add it. New channels in that group come along by themselves.
- **All groups, also new ones** also takes groups that the provider adds later.
- **Only chosen** hides the rest.
- **Chosen by** shows whether a group is in because you ticked it or because of a rule, and which rule.
- The groups that are chosen stand on top, under **In the filter**; the rest is under **Other groups**. A new rule shows its groups there at
  once. A group that you tick yourself stays where it is until you search, change a rule or open the step again.
- The line below the total, for example "3 ticked · 3 by a rule · 37 items", tells how the groups came in.

The right column, **Custom rules**, adds groups by their name, for example every group that starts with `XX|`. The text below the field shows
which groups match before you add the rule. New groups that match come along by themselves.

| Button | What it does |
| --- | --- |
| Add rule | Adds every group that matches |
| Add as exception | Leaves the matching groups out of the rules above, or out of "All groups" |
| To ticks | Replaces the rule by the groups it matches now; new groups no longer come along |
| Edit, ✕ | Changes or removes the rule |

Unticking a group that a rule brings in makes an exception for that group.

### 4. Channels and order

![Step 4: the channels of the provider on the left, your own list on the right](./images/filter-wizard/06-step-4-your-list.png)

You can choose items without a target, but own groups and order belong to one; the screen asks for it. With several types,
choose the type above the columns.

**The left column decides what is in the list:**

- Tick a whole group, or open it and tick single items.
- To keep only a few channels of a group: untick the group, open it and tick those channels. The group stays in sight while you work.
- "come along" means that new items in the group are added by themselves.
- **Rule…** keeps only items with a certain name, for example names that contain `HD`.
- **Also show other groups** lists the groups that you did not choose.
- **Drag a channel to your list** to add it at the place, or in the group, where you drop it. Next to the rows, it goes to the group where it
  belongs. A channel that is in your list already moves.

**The right column, "Your list", is what the target publishes, in that order:**

- **Drag a channel** by its row. A line shows where it lands. Drop it between channels of the same group or of another open group, or on the
  name of a group to put it in that group.
- **Several channels at once**: tick them and drag one of them, or choose a group at the bottom and press **Move here**.
- **Also add here** puts a channel in a second group and leaves it in the first.
- **Drag a group** by its title to move the whole group.
- The arrows move one place at a time.
- **✕** behind a channel takes it out of the filter. It is the same as unticking it on the left, where you can tick it again.
  Dragging it to the left column does that too, for all selected channels at once.
- **+ Group** makes a group of your own, and **Rename** changes the name in the output.
- **Sort…** (one group) and **Sort all…** set an automatic order: names that contain certain words first, then A to Z, Z to A, or as the
  provider.
- **Other sort rules…** shows and changes the sort rules of the target that come after your own order.

Clear the search field of your list before you change the order.

Selected channels, ready to move to a group of your own:

![Four ticked channels with the button Move here](./images/filter-wizard/05-step-4-move-channels.png)

Dragging a channel; the line shows where it lands:

![A line between two channels while dragging](./images/filter-wizard/07-step-4-drag.png)

Dragging a channel from the provider on the left to a place in your list:

![A line in the group My favourites while a channel is dragged from the left column](./images/filter-wizard/15-step-4-drag-from-provider.png)

An automatic order for one group:

![Window with the sort order of a group](./images/filter-wizard/08-sort-a-group.png)

What you place by hand comes first, then the automatic order, then the order of the provider. You only need to place the channels that matter
to you: new channels come after them.

The order counts for Xtream and M3U outputs, not for STRM.

## Saving

**Save…** first shows what will happen: how many items are added and removed, and which lines change in which file. Nothing is written until you
press **Save** in that window. A backup of each changed file is made first.

![Save window with the number of items and the lines that change in each file](./images/filter-wizard/09-save.png)

If you opened a filter from a target and other targets use it too, you choose where the change counts:

- **Only target …** makes a copy with its own name for this target.
- **Everywhere** changes the filter for all targets that use it.

## From a target

The filter field of a target in **Sources** is a list of filters:

![The filter field in the form of a target, with two filters](./images/filter-wizard/13-target-two-filters.png)

- **Add a filter…** chooses an existing one. With several filters, an item passes if one of them lets it through.
- **Edit** opens the filter in the Templates screen, with a button to go back to the target.
- **+ New filter** starts a new one for this target.

The filter opened with **Edit**, with the button back to the target at the top:

![A filter opened from the target living_room](./images/filter-wizard/14-edit-from-target.png)

A filter that is written in the target itself still works. When you edit it, it gets a name and moves to the templates on save.

## Mapping scripts

If a [mapping script](./mapping-dsl.md) of the target makes groups, step 4 shows its result, marked "by script". **Script…** offers three choices:

| Choice | Result |
| --- | --- |
| Keep and adjust | The script stays. Your changes come after it and win |
| Convert to own groups | Your own groups replace the script. Only possible when the script does nothing but choose groups |
| Edit as text | Change the script itself |

## What is written

For a filter with the name `my_tv`. Parts that you do not use are not written.

| Where | What |
| --- | --- |
| `template.yml` if it has templates, otherwise `source.yml` | The filter `my_tv` |
| The same file | Order lists such as `my_tv_groups_live` and `my_tv_order_live`. They belong to the filter and are not in the overview |
| Target in `source.yml` | `filter: "!my_tv!"`, `sort` for the order, `favourites` for items in a second group |
| `mapping.yml` | A mapping `my_tv` for renamed groups, own groups and moved items |

Comments and layout inside the parts that change can get lost. The rest of these files stays as it is; if a change would touch other settings,
the save is refused.

## Limits

- Files in a template directory (`template.d/`) are shown but not changed.
- The steps cannot show every filter. **Advanced: the filter as text** at the bottom always shows the text, and says why when the steps cannot show
  it. Such a filter keeps working.
- A single item can only be chosen when its address holds a number. Otherwise the tag "group only" is shown, and only the whole group can be
  chosen.
- Items that the provider removed are marked "not at the provider", with a button to remove them.
- Some steps of a target run after the filter and are not in the counts, such as failover groups, bouquets, plugins or changes made in
  **Playlist > Explore**. The wizard names the ones that your target uses.
- A filter that is used as `persist` filter of a target cannot be deleted.
- With very large playlists the first count of a filter takes a few seconds and uses extra memory, which is released a few minutes later.

## Common questions

| Question | Answer |
| --- | --- |
| My new target is empty | It has no filter yet, or it was not updated. Run an update for it |
| I saved, but the list did not change | The change counts from the next update of the target |
| Texts show as "key not found" after an upgrade | Reload the page without the browser cache |
| A channel is missing | Check the group in step 4: is the channel ticked, does **Rule…** leave it out, or does an exception in step 3 leave out its group? |
