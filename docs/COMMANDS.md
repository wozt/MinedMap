# Operator commands

Use `/minedmap` or `/mm` in game; in the server console omit the leading slash. Permission: `minedmap-pumpkin:admin`, default operator level 4.

| Command suffix | Effect |
|---|---|
| fullrender [all\|overworld\|nether\|end] | Render existing saved terrain, all dimensions by default |
| missingrender [all\|overworld\|nether\|end] | Skip compatible cached chunks; repair omissions |
| radiusrender <blocks> | In-game player only, 1–10000 blocks, current dimension |
| pause / resume | Suspend/resume rendering, HTTP remains available |
| cancel | Cancel job/current work, retain existing maps |
| clearworld <all\|overworld\|nether\|end> | **Deletes selected generated map cache**, cancels job and pauses |
| budget <chunks> | 1–64 offline chunks per callback |
| timebudget <ms> | 1–30 ms soft time budget |
| mintps <tps> | 10–20, default 18 |
| status / help | JSON status / command help |

Offline work reads only existing saved chunks via Pumpkin. No new terrain is generated. Only one offline job/checkpoint can be active; cancel deliberately before replacing it. `the_nether` and `the_end` are accepted dimension aliases. Avoid `clearworld` unless you explicitly intend to discard generated map data. No command above should delete Minecraft world terrain.
