# Currency Converter

Open **Item Tools**, search for **Currency Converter**, then choose **Open tool**. The converter works without the game or Path of Building running.

## Save a manual quote

Choose **Manual quote**, enter your PoE 2 league, and pick or type the two currencies. Enter the amounts offered on each side of the quote. You can add a short source label such as “Observed exchange quote”. Choose **Save manual quote**.

For example, save 7 Exalted Orbs for 2 Divine Orbs and enter 12 as the stack quantity. The converter displays about 3.42857143 Divine Orbs and both per-unit values. **Swap currencies** reverses the direction while keeping the stack quantity. The app saves the quote, source label, and recorded time for that league and pair. You can return to the same pair in either direction while offline.

## Look up a completed exchange hour

Choose **GGG completed hour**, select an hour in UTC, and choose **Load completed hour**. Once it has loaded, select the exact league from the menu. The currency menus include common orbs and the public base IDs seen in that league and hour. Greater and Perfect variants use separate markets. A full base ID works anywhere the corresponding currency name is accepted. [GGG Currency Exchange API](https://www.pathofexile.com/developer/docs/reference#currency-exchange)

The result shows the starting time, league, and how many units of each currency traded. It divides one side's total units by the other's to estimate a historical average, then rounds only for display. Use it as historical context when deciding whether to look up a current quote. An hour is marked **Stale** two hours after it ended. Missing data, zero volume, and fewer than five units traded on either side are marked **Unavailable**. The app keeps up to eight completed hours locally. Times marked **Saved offline** can be used without another request.

The app contacts GGG only when you choose to load an uncached hour. Requests contain the PoE 2 realm and hour. The league selection, currency pair, quantities, and manual quotes stay local. The app waits until the next hourly boundary after GGG reports the end of the stream and respects retry delays reported by the service. GGG can remove older hours, and a local manual quote remains available separately when the exchange cannot be reached. [GGG rate limits](https://www.pathofexile.com/developer/docs#rate-limits)
