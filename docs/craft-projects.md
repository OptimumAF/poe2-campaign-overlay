# Craft Projects

Open **Item Tools**, search for **Craft Projects**, and choose **Open tool**. Give the project a target, copy the starting item from the English PoE 2 client, and choose **Paste base**. If you already inspected an item in this Settings window, choose **Use inspected item**.

## Plan the recipe

Enter one step per line. Each step has an action, materials, a success branch, and a retry branch. Use a numbered step or **Done** for each branch. Separate multiple materials with commas. Use a dash for a step that needs none.

```text
Roll a modifier | 1 Exalted Orb | 2 | 1
Finish the item | 1 Vaal Orb | Done | Done
```

Under **Materials currently owned**, enter one quantity and currency name per line. Update this list when your available stock changes. It’s a snapshot you control. **Record & Review** shows which materials you still need for the next step and tracks the total you’ve recorded using.

## Track a trade budget or play SSF

Choose **SSF** to track quantities alone. In **Trade** mode, enter the exact PoE 2 league, a budget currency, and a total spend cap. Enter what you paid for the base in that currency. Use zero for a free base or leave it blank if the amount is unknown. You can add a comparable listing and its asking price in the same currency.

Use [Currency Converter](currency-converter.md) to save league-specific manual quotes for offline use or to cache a completed exchange hour. Choose your estimate source in **Plan & Budget**, then save. The app converts a material line once when you record an attempt and keeps its original source and value. New quotes change the next-attempt estimate. They leave the history intact.

Actual outlay uses the payments you entered. The next-attempt estimate covers the materials you still need after accounting for your stock. The purchase comparison uses the asking price you entered and the same remaining budget. The tool shows missing payments or quotes as unknown and leaves retry odds and the total cost to finish unspecified.

## Record and resume

Craft in PoE 2. Copy the resulting item, choose **Paste result**, select **Success** or **Retry**, and check the actual materials consumed. Enter any actual payment in your budget currency. Choose **Record attempt**. The result becomes the current item and the recipe follows the selected branch. An unchanged result is valid, including a failed roll.

When you reopen Craft Projects, the last saved project shows the resulting item, next step, and attempt history. Use **Undo last attempt** to reverse a mistaken or duplicate record and re-enter the correction. The recipe, base, league, and budget currency are fixed once the project has an attempt. Use **New** to keep the old ledger and start another target. Each profile can hold up to 12 projects, and each project can keep up to 100 attempts.

Projects and copied item text are saved locally for the campaign profile. The tool reads clipboard text when you ask it to paste, and you apply currency and make purchases yourself in the game.
