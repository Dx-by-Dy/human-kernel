# Requirements: orders with stock (the example of human-kernel)

A small shop sells items by SKU. This is the example the framework's README follows.

## Rules

- **R-ORD-1.** A customer places an order for one unit of an item (a SKU) at a positive amount in cents.
- **R-ORD-2.** Placing an order reserves one unit of the item. If the item has no stock, the order ends as out of stock.
- **R-ORD-3.** An order not paid within 24 hours of placing is cancelled.
- **R-ORD-4.** Only the customer who placed an order pays for it or cancels it.
- **R-ORD-5.** A payment of exactly the order's amount pays it, and the paid order ships its reserved unit.
- **R-ORD-6.** A cancelled order gives its reserved unit back to stock.
- **R-ORD-7.** A customer has at most 3 orders waiting for payment; a further order is refused.
- **R-ORD-8.** A customer sees their orders and the status of each.
- **R-STK-1.** The warehouse adds units of an item to its stock. Stock holds at most 1000000 units of one item.
