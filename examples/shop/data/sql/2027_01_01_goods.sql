-- timestamp: 2027-01-01 10:05
insert into category (id, name) values (1, 'Kitchen'), (2, 'Desk'), (3, 'Garden');

insert into product (category_id, name, about, price, stock, picture) values
    (1, 'Teapot', 'Stoneware, for four cups. The lid stays on when you pour.', 3450, 12, '/pictures/teapot.svg'),
    (1, 'Cup', 'Fits under every coffee machine, and into the dishwasher.', 890, 80, '/pictures/cup.svg'),
    (1, 'Bread board', 'Oak from one piece, with a groove for the crumbs.', 2900, 15, '/pictures/board.svg'),
    (1, 'Kitchen knife', 'A blade of 18 cm that can be sharpened again and again.', 5600, 7, '/pictures/knife.svg'),
    (2, 'Notebook', 'A5, 192 pages with dots. It stays open where you open it.', 1450, 60, '/pictures/notebook.svg'),
    (2, 'Fountain pen', 'Steel nib, medium. With a converter for ink from the bottle.', 4200, 9, '/pictures/pen.svg'),
    (2, 'Desk lamp', 'Warm light, and an arm that stays where you put it.', 7900, 5, '/pictures/lamp.svg'),
    (2, 'Paper clips', 'A hundred of them, in a tin that closes.', 350, 200, '/pictures/clips.svg'),
    (3, 'Watering can', 'Five litres, zinc. The rose comes off.', 3900, 11, '/pictures/can.svg'),
    (3, 'Garden gloves', 'Leather palms. Sizes do not matter much here.', 1900, 24, '/pictures/gloves.svg'),
    (3, 'Hand trowel', 'Forged from one piece, with a handle of ash.', 2250, 0, '/pictures/trowel.svg'),
    (3, 'Flower pot', 'Clay, 20 cm, with a hole and a saucer.', 1200, 40, '/pictures/pot.svg');
