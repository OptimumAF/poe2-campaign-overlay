# Campaign Profiles

Open **Settings → Campaign Edition → Campaign Profiles**. Choose **New run**, enter the in-game character and a run name, and optionally enter a league. Select the edition you plan to use. A different run name gives a character a separate save even if a prior character had the same name.

Choose a saved profile and **Use on next launch**. Close the overlay before launching it again. The Profiles screen shows the active profile and the one queued for the next launch. When a named run first sees an area, it can show the route while it waits for the log to identify the character. Automatic confirmations start when the selected character is identified. If the log identifies a different character, the overlay shows a profile mismatch and keeps the saved run available. You can browse the guide manually in either state.

Choose **Archive profile** to hide a run from the default list. Use **Show archived** and **Unarchive profile** to bring it back. If you're playing the archived profile, select another profile for your next launch.

## Make a backup

Choose a saved profile and **Save backup**. Enter a name and choose a destination for the JSON file. The backup includes the profile's saved character names, campaign checks and observations, rewards and reward choices, route preferences, cleanup plans, and saved town searches. The two options add your linked build and its saved quest plans, or your visual settings and HUD placement. Both are off by default for a portable backup. The destination computer uses its own client log setting.

Keep the backup in a folder you control. The file may include private character names, user-entered text and build details.

## Restore a backup

On the other installation, choose **Open backup** and review its source, saved data, and proposed destination. Enter a new run name. Backups that have a selected character keep that name. For an unassigned legacy backup, enter the character for the new run. Historical checks and unmatched entries keep their original saved identity.

Use **Restore into new run** to copy the data. For backups with saved placement, select the appearance option to use it on this computer. You can keep a restored copy alongside the original, choose which copy to play, or archive either one. If the destination name is already in use, choose another name.

If a restore stops partway, return to **Campaign Profiles → Resume restore**. **Set aside restore** saves a recovery backup in the app folder so you can try another run name. Files already copied to the abandoned name remain available for recovery.

## Local storage

Existing default and named league saves retain their side-by-side layout. A new run stores its documents beside the executable using names such as `progress.early-access.fixture-league.fixture-run.json`. Named runs keep their own linked builds, quest plans, appearance, route preferences and rewards. The installer preserves profile data during an upgrade.
